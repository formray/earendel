import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, expect, it, vi } from "vitest";
import { FindModels } from "./FindModels";
import { Models } from "./pages/Models";

// Keep useHostRead, reload and polling real. Only the host transport is simulated.
const request = vi.hoisted(() => vi.fn());
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  api: () => ({ host: () => ({ request }) }),
  refreshModels: async () => {},
}));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  request.mockReset();
  localStorage.clear();
});

it("keeps a search on its own page and reads the host inventory once per Models visit", async () => {
  const file = { repo: "org/test", path: "/off/test.gguf" };
  request.mockImplementation(async (_method: string, url: string) => {
    switch (url) {
      case "/models/found": return { found: [file], transfers: [] };
      case "/models/inspect": return { architecture: "m", gb: 4, ctx: 32768, fits: { light: true } };
      case "/models/search?q=test": return { repos: [{ repo: file.repo }] };
      default: return {};
    }
  });
  const mac = <Models sub={0} title="On the Mac" />;
  const hub = <Models sub={4} title="Hugging Face" />;
  const view = render(mac, { wrapper: Tooltip.Provider });
  await act(async () => view.rerender(hub));
  fireEvent.change(screen.getByRole("textbox", { name: "Search Hugging Face" }), { target: { value: "test" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Search" })); });
  expect(screen.getByText("Use for Light")).toBeTruthy();
  await act(async () => view.rerender(mac));
  expect(screen.queryByRole("textbox", { name: "Search Hugging Face" })).toBeNull();
  await act(async () => view.rerender(hub));
  expect(screen.getByDisplayValue("test")).toBeTruthy();
  expect(screen.getByText("Use for Light")).toBeTruthy();
  for (const route of ["/models/found", "/models/inspect", "/models/catalog", "/models/search?q=test"]) {
    expect(request.mock.calls.filter(([, path]) => path === route)).toHaveLength(1);
  }
});

it("offers an unranked search result directly after download and only for the measured levels", async () => {
  vi.useFakeTimers();
  const repo = "org/S";
  const file = { repo, path: "/off/org/S/s.gguf", file: "s.gguf" };
  const key = "org/S/s.gguf";
  const posts = (path: string) => request.mock.calls.filter(([m, p]) => m === "POST" && p === path).map(([, , body]) => body);
  let state = "idle";
  request.mockImplementation(async (_method: string, url: string) => {
    switch (url) {
      case "/models/found": return {
        found: state === "installed" ? [file] : [],
        transfers: state === "idle" ? [] : [{ key, state, done: 50, total: 100 }],
      };
      case "/models/search?q=S": return { repos: [{ repo }, { repo: "other/S" }] };
      case "/models/files?repo=org%2FS": return { revision: "a".repeat(40), files: [{ file: file.file, size_bytes: 3e9, sha256: "b".repeat(64) }] };
      case "/models/download": state = "downloading"; return { state };
      case "/models/inspect": return { architecture: "m", gb: 4, ctx: 32768, fits: { medium: true } };
      case "/models/use": return {};
      default: throw new Error(url);
    }
  });
  const click = (name: string) => act(async () => { fireEvent.click(screen.getByRole("button", { name })); });
  await act(async () => { render(<FindModels discover machine={null} onChanged={() => {}} />, { wrapper: Tooltip.Provider }); });
  fireEvent.change(screen.getByRole("textbox", { name: "Search Hugging Face" }), { target: { value: "S" } });
  await click("Search");
  await act(async () => { fireEvent.click(screen.getAllByRole("button", { name: "File…" })[0]!); });
  await click("Download · 3.0 GB");
  expect(screen.getByText(/50%/)).toBeTruthy();
  expect(screen.queryByText("Use for Medium")).toBeNull();
  state = "installed";
  await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
  expect(posts("/models/inspect")).toEqual([{ gguf: file.path }]);
  expect(posts("/models/use")).toEqual([]);
  expect(screen.getAllByRole("button", { name: /^Use for / }).map((b) => b.textContent)).toEqual(["Use for Medium"]);
  await click("Use for Medium");
  expect(posts("/models/use")).toEqual([{ role: "medium", gguf: file.path }]);
  const count = request.mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(request.mock.calls).toHaveLength(count);
});

it("does not bring back a dismissed search when a late reply arrives", async () => {
  let answer!: (result: unknown) => void;
  const waiting = new Promise((resolve) => { answer = resolve; });
  request.mockImplementation(async (_method: string, url: string) => url === "/models/search?q=late" ? waiting : {});
  await act(async () => { render(<Models sub={4} title="Hugging Face" />, { wrapper: Tooltip.Provider }); });
  const field = screen.getByRole("textbox", { name: "Search Hugging Face" });
  fireEvent.change(field, { target: { value: "late" } });
  fireEvent.click(screen.getByRole("button", { name: "Search" }));
  expect(screen.getByText("Searching Hugging Face…")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  await act(async () => { answer({ repos: [{ repo: "org/late" }] }); });
  expect(screen.getByRole("tab", { name: /Light/ })).toBeTruthy();
  expect(screen.queryByText("org/late")).toBeNull();
  expect(screen.queryByText(/Not tested by Earendel/)).toBeNull();
  expect(document.activeElement).toBe(field);
  expect(request.mock.calls.filter(([m]) => m === "POST")).toHaveLength(0);
});

it("puts a refused download next to the button and allows retry", async () => {
  const sha256 = "b".repeat(64);
  request.mockImplementation(async (_method: string, url: string) => {
    if (url === "/models/found") return { found: [], transfers: [] };
    if (url === "/models/files?repo=org%2FS") return { revision: "a".repeat(40), files: [{ file: "s.gguf", size_bytes: 3e9, sha256 }] };
    if (url === "/models/download") throw new Error("Read-only preview");
    return { repos: [{ repo: "org/S" }] };
  });
  const click = (name: string) => act(async () => { fireEvent.click(screen.getByRole("button", { name })); });
  await act(async () => { render(<FindModels discover machine={null} onChanged={() => {}} />, { wrapper: Tooltip.Provider }); });
  fireEvent.change(screen.getByRole("textbox", { name: "Search Hugging Face" }), { target: { value: "S" } });
  await click("Search");
  await click("File…");
  await click("Download · 3.0 GB");
  expect(screen.getByRole("alert").closest("article")?.getAttribute("aria-label")).toBe("org/S");
  expect(screen.getByRole("alert").textContent).toContain("Read-only preview");
  expect(screen.getByRole("button", { name: "Download · 3.0 GB" }).matches(":disabled")).toBe(false);
});

it("protects shared files while keeping local files manageable", async () => {
  request.mockImplementation(async (_method: string, url: string) => url === "/models/found" ?
    { found: [{path:"/shared/a.gguf",borrowed:true},{path:"/preview/b.gguf"}] } :
    { architecture:"x",gb:2,ctx:32768,fits:{light:true} });
  await act(async () => { render(<FindModels machine={null} onChanged={() => {}} />, { wrapper: Tooltip.Provider }); });
  expect(screen.getAllByRole("button", { name: "Remove from the Mac" })).toHaveLength(1);
  expect(screen.getAllByRole("button", { name: "Use for Light" })).toHaveLength(2);
});

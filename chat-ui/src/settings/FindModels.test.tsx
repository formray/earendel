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

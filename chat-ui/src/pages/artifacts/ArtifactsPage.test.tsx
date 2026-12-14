import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import type { EarendelShell } from "@shell";
import { onCommand } from "@/frame/shell";
import { currentRoute } from "@/state/route";
import { currentPage } from "../route";
import { closePage, useBrowser } from "@/workspace/browser/history";
import { useWorkspace } from "@/workspace/store";
import { PageView } from "../PageView";
import { fakeHost, renderPage } from "../testing";
import { artifact } from "./fixtures";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  delete window.earendelShell;
  location.hash = "";
});

const site = artifact();
const tool = artifact({ id: "b".repeat(32), name: "snake", relative: "snake", kind: "program", preview: null, project: "games", chat_id: null, chat_title: "Snake", verification: { verified: false, label: "", detail: "The tests did not run" } });
const notes = artifact({ id: "c".repeat(32), name: "notes.md", relative: "notes.md", kind: "document", preview: "text", project: "games", chat_title: null });

const withShell = (members: Partial<EarendelShell>) => (window.earendelShell = members as EarendelShell);
const open = () => renderPage(<PageView name="artifacts" />);

/** Opens a row's «…» menu (Radix opens it on pointer down). */
function menu(name: string) {
  const button = screen.getByRole("button", { name: `Actions for ${name}` });
  fireEvent.pointerDown(button, { button: 0, ctrlKey: false });
  return screen.getByRole("menu");
}

describe("Artifacts page", () => {
  it("lists each delivery with its kind, size, verdict and chat, and counts the tabs", async () => {
    fakeHost((m, p) => (m === "GET" && p === "/earendel/artifacts" ? [200, { artifacts: [site, tool, notes] }] : undefined));
    open();
    const list = await screen.findByRole("list", { name: "Artifacts" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(3);
    expect(within(list).getAllByText("Verified")).toHaveLength(2);
    expect(within(list).getByText("With reservations")).toBeTruthy();
    expect(screen.getByRole("button", { name: "All 3" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Programs 1" }));
    expect(within(screen.getByRole("list", { name: "Artifacts" })).getAllByRole("listitem")).toHaveLength(1);
  });

  it("searches every word and says when nothing matches", async () => {
    fakeHost(() => [200, { artifacts: [site, tool] }]);
    open();
    const search = await screen.findByRole("searchbox", { name: "Search artifacts…" });
    fireEvent.change(search, { target: { value: "landing page" } });
    expect(within(await screen.findByRole("list", { name: "Artifacts" })).getByText("index.html")).toBeTruthy();
    fireEvent.change(search, { target: { value: "nothing like it" } });
    expect(screen.getByText("No artifact matches this search or filter.")).toBeTruthy();
  });

  it("opens the chat a delivery came from", async () => {
    fakeHost(() => [200, { artifacts: [site] }]);
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Open the chat site · Landing page" }));
    expect(currentRoute()).toBe("c1");
  });

  it("previews a text file beside the list and closes when asked", async () => {
    fakeHost((_m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [notes] }] : p === `/earendel/artifacts/${notes.id}/content` ? [200, "# Notes"] : undefined));
    open();
    fireEvent.click(await screen.findByText("notes.md"));
    const panel = screen.getByRole("complementary", { name: "Preview" });
    expect((await within(panel).findByLabelText("Text of notes.md")).textContent).toBe("# Notes");
    fireEvent.click(within(panel).getByRole("button", { name: "Close the preview" }));
    expect(screen.queryByRole("complementary", { name: "Preview" })).toBeNull();
  });

  it("says when the previewed file is gone", async () => {
    fakeHost((_m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [notes] }] : [404, { reason: "not_found" }]));
    open();
    fireEvent.click(await screen.findByText("notes.md"));
    expect(await screen.findByText("The file is no longer where Arc delivered it.")).toBeTruthy();
  });

  it("copies to the Desktop and says where, or why not", async () => {
    let refuse = false;
    fakeHost((_m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : refuse ? [409, { saved: false, reason: "too_large" }] : [200, { saved: true, name: "index 2.html", path: "/Users/p/Desktop/index 2.html" }]));
    open();
    await screen.findByText("index.html");
    fireEvent.click(within(menu("index.html")).getByRole("menuitem", { name: "Copy to the Desktop" }));
    expect(await screen.findByText("Copied to the Desktop as “index 2.html”.")).toBeTruthy();
    refuse = true;
    fireEvent.click(within(menu("index.html")).getByRole("menuitem", { name: "Copy to the Desktop" }));
    expect(await screen.findByText("index.html is too large for a copy on the Desktop.")).toBeTruthy();
  });

  it("offers Open and Show in Finder only with the shell, and sends the path", async () => {
    fakeHost(() => [200, { artifacts: [tool] }]);
    open();
    await screen.findByText("snake");
    expect(within(menu("snake")).queryByRole("menuitem", { name: "Open the program" })).toBeNull();
    cleanup();
    const revealInFinder = vi.fn(async () => undefined);
    const openPath = vi.fn(async () => Promise.reject(new Error("no app")));
    withShell({ openPath, revealInFinder });
    open();
    await screen.findByText("snake");
    fireEvent.click(within(menu("snake")).getByRole("menuitem", { name: "Show in Finder" }));
    await waitFor(() => expect(revealInFinder).toHaveBeenCalledWith(tool.path));
    fireEvent.click(within(menu("snake")).getByRole("menuitem", { name: "Open the program" }));
    expect(await screen.findByText("No app opens snake.")).toBeTruthy();
  });

  it("a web page's live preview opens in the shell's browser with its console, beside the Browser panel", async () => {
    fakeHost((m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : p === `/earendel/artifacts/${site.id}/content` ? [200, "<h1>Hi</h1>"] : m === "POST" && p === `/earendel/artifacts/${site.id}/live` ? [200, { url: "http://127.0.0.1:52011/" }] : undefined));
    const browserOpen = vi.fn(async () => undefined);
    withShell({ browser: { open: browserOpen } as Partial<EarendelShell["browser"]> as EarendelShell["browser"] });
    // The Browser tab opens as the page's, not as the person's ⌥⌘2 (which also gives the address field the keys, B12).
    const panel = vi.fn();
    const off = onCommand("panel", panel);
    open();
    fireEvent.click(await screen.findByText("index.html"));
    fireEvent.click(screen.getByRole("button", { name: "Live preview, with the console" }));
    await waitFor(() => expect(browserOpen).toHaveBeenCalledWith("http://127.0.0.1:52011/", { console: true }));
    const { useWorkspace } = await import("@/workspace/store");
    expect(useWorkspace.getState().tabs.selected).toBe("browser");
    expect(useWorkspace.getState().open).toBe(true);
    expect(panel).not.toHaveBeenCalled();
    expect(currentPage()).toBeNull();
    off();
  });

  it("without the shell, the live preview opens in the Browser panel's frame beside the chat, never over the Earendel page", async () => {
    fakeHost((m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : p === `/earendel/artifacts/${site.id}/content` ? [200, "<h1>Hi</h1>"] : m === "POST" && p === `/earendel/artifacts/${site.id}/live` ? [200, { url: "http://127.0.0.1:52011/k3y/index.html" }] : undefined));
    const opened = vi.fn();
    vi.stubGlobal("open", opened);
    useBrowser.setState(closePage());
    open();
    fireEvent.click(await screen.findByText("index.html"));
    fireEvent.click(screen.getByRole("button", { name: "Live preview, with the console" }));
    await waitFor(() => expect(useBrowser.getState().url).toBe("http://127.0.0.1:52011/k3y/index.html"));
    expect(useWorkspace.getState().tabs.selected).toBe("browser");
    // A page hides the panel: the preview goes back to the chat, where the panel and its ✕ are.
    expect(currentPage()).toBeNull();
    expect(opened).not.toHaveBeenCalled();
    useBrowser.setState(closePage());
  });

  it("stops the live server when the browser view showing it closes, and only then", async () => {
    const calls = fakeHost((m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : p === `/earendel/artifacts/${site.id}/content` ? [200, "<h1>Hi</h1>"] : m === "POST" && p === `/earendel/artifacts/${site.id}/live` ? [200, { url: "http://127.0.0.1:52011/k3y/index.html" }] : m === "POST" && p === "/earendel/artifacts/live/stop" ? [200, {}] : undefined));
    const browserOpen = vi.fn(async () => undefined);
    withShell({ browser: { open: browserOpen } as Partial<EarendelShell["browser"]> as EarendelShell["browser"] });
    open();
    fireEvent.click(await screen.findByText("index.html"));
    fireEvent.click(screen.getByRole("button", { name: "Live preview, with the console" }));
    await waitFor(() => expect(browserOpen).toHaveBeenCalled());
    const closed = (url: string) => window.dispatchEvent(new CustomEvent("earendel:browser-closed", { detail: { url } }));
    closed("https://example.com/");
    expect(calls).not.toContain("POST /earendel/artifacts/live/stop");
    closed("http://127.0.0.1:52011/k3y/about.html");
    await waitFor(() => expect(calls).toContain("POST /earendel/artifacts/live/stop"));
    closed("http://127.0.0.1:52011/k3y/index.html");
    expect(calls.filter((c) => c === "POST /earendel/artifacts/live/stop")).toHaveLength(1);
  });

  it("refuses a live address that is not a private 127.0.0.1 port", async () => {
    fakeHost((m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : p === `/earendel/artifacts/${site.id}/content` ? [200, "<h1>Hi</h1>"] : m === "POST" && p === `/earendel/artifacts/${site.id}/live` ? [200, { url: "http://example.com:8080/" }] : undefined));
    const browserOpen = vi.fn(async () => undefined);
    withShell({ browser: { open: browserOpen } as Partial<EarendelShell["browser"]> as EarendelShell["browser"] });
    open();
    fireEvent.click(await screen.findByText("index.html"));
    fireEvent.click(screen.getByRole("button", { name: "Live preview, with the console" }));
    expect(await screen.findByText("Live preview not available for index.html.")).toBeTruthy();
    expect(browserOpen).not.toHaveBeenCalled();
  });

  it("tells an older host from an empty list", async () => {
    fakeHost(() => [404, {}]);
    open();
    expect(await screen.findByText("Page not available")).toBeTruthy();
    cleanup();
    fakeHost(() => [200, { artifacts: [] }]);
    open();
    expect(await screen.findByText("No artifacts yet")).toBeTruthy();
  });
});

describe("Artifacts › Live preview of another chat's page (B9)", () => {
  it("shows the page's own chat first, and opens the preview only once that chat is shown", async () => {
    const { useStore } = await import("@/state/store");
    const { emptyApp } = await import("@/state/app");
    fakeHost((m, p) => (p === "/earendel/artifacts" ? [200, { artifacts: [site] }] : p === `/earendel/artifacts/${site.id}/content` ? [200, "<h1>Hi</h1>"] : m === "POST" && p === `/earendel/artifacts/${site.id}/live` ? [200, { url: "http://127.0.0.1:52011/" }] : undefined));
    const browserOpen = vi.fn(async () => undefined);
    withShell({ browser: { open: browserOpen } as Partial<EarendelShell["browser"]> as EarendelShell["browser"] });
    const chat = (id: string) => ({ id, title: id, created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1 });
    useStore.setState((s) => ({ conv: { conversation: chat("other") } as never, app: { ...emptyApp(), ...s.app, conversations: { other: chat("other"), c1: chat("c1") } } }));
    open();
    fireEvent.click(await screen.findByText("index.html"));
    fireEvent.click(screen.getByRole("button", { name: "Live preview, with the console" }));
    await waitFor(() => expect(currentRoute()).toBe("c1"));
    expect(browserOpen).not.toHaveBeenCalled();
    useStore.setState({ conv: null });
  });
});

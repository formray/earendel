import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { onCommand } from "@/frame/shell";
import { navigate } from "@/state/route";
import { useStore } from "@/state/store";
import { showPage } from "../browser/delivered";
import { FilePreview } from "./FilePreview";
import { useFileSelection } from "./selection";
import type { DocState } from "./useDocument";

vi.mock("../editor/CodeEditor", () => ({ CodeEditor: () => null }));

const id = "a".repeat(32);
const path = "demo site/index.html";
const page = { id, kind: "web", relative: path, project_path: "/work/a", chat_id: "a" };
const url = "http://127.0.0.1:52011/secret/demo%20site/index.html";
const html = '<div>starting…</div><script src="./renderer.js"></script>';
const browser = { openHtml: vi.fn(), open: vi.fn() };
const request = vi.fn();
let off: () => void;

function show(text = html, dirty = false) {
  const doc = { status: "open", path, text, dirty, file: { kind: "text", text, writable: true } } as DocState;
  render(<FilePreview conversation="a" doc={doc} arcWorking={false} edit={vi.fn()} save={vi.fn()} resolve={vi.fn()} />, { wrapper: Tooltip.Provider });
  fireEvent.click(screen.getByRole("button", { name: "Open in browser" }));
}

beforeEach(() => {
  navigate("a");
  useFileSelection.setState({ path });
  const api = { base: "/chat/v1", request: vi.fn(async () => ({ dir: "/work/a", exists: true })), host: () => ({ request }) };
  useStore.setState({ api: api as unknown as ChatApi, activeId: "a", conv: { conversation: { id: "a", project: "project-a" } } as never, toast: undefined });
  vi.stubGlobal("earendelShell", { browser });
  off = onCommand("open-url", (address) => { if (address) showPage(address); });
});
afterEach(() => {
  cleanup();
  off();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  navigate(null);
  useFileSelection.setState({ path: null });
  useStore.setState({ activeId: null, conv: null, api: null });
});

describe("Open in browser from Files", () => {
  it("uses the delivered project and exact relative path, retaining the secret and nested base for scripts", async () => {
    request.mockResolvedValueOnce({ artifacts: [
      { ...page, id: "b".repeat(32), project_path: "/work/b" },
      { ...page, id: "c".repeat(32), relative: "index.html" },
      page,
    ] }).mockResolvedValueOnce({ url });
    show();
    expect(browser.openHtml).not.toHaveBeenCalled();
    await waitFor(() => expect(browser.open).toHaveBeenCalledWith(url));
    expect(request.mock.calls).toEqual([["GET", "/artifacts"], ["POST", `/artifacts/${id}/live`]]);
  });

  it.each([["<script>run()</script>", false], ['<img src="data:image/png;base64,AAAA">', false], ['<p>From "Rome"</p>', false], [html, true]] as const)(
    "keeps standalone pages and unsaved editor text in memory (%s, dirty %s)", (text, dirty) => {
      show(text, dirty);
      expect(browser.openHtml).toHaveBeenCalledWith(text, "index.html");
      expect(request).not.toHaveBeenCalled();
    },
  );

  it("plays a standalone classic script with quoted text that sounds like a module source", () => {
    const source = '<script>console.warn(`Converting from "srgb-linear" to "display-p3"`)</script>';
    show(source);
    expect(browser.openHtml).toHaveBeenCalledWith(source, "index.html");
    expect(request).not.toHaveBeenCalled();
  });

  it.each([
    '<style>body{background:url(../photo.png)}</style>',
    '<script type="module">import "./view.js"</script>',
    '<script type="module">import { mount } from "./view.js"</script>',
    '<script>import("./view.js")</script>',
    '<script>fetch("data.json")</script>',
  ])(
    "loads relative resources in %s", async (text) => {
      request.mockResolvedValueOnce({ artifacts: [page] }).mockResolvedValueOnce({ url });
      show(text);
      await waitFor(() => expect(browser.open).toHaveBeenCalledWith(url));
    },
  );

  it("drops a late live response after leaving Files", async () => {
    let finish!: () => void;
    request.mockResolvedValueOnce({ artifacts: [page] }).mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve({ url }); }));
    show();
    await waitFor(() => expect(request).toHaveBeenCalledTimes(2));
    cleanup();
    await act(async () => finish());
    expect(browser.open).not.toHaveBeenCalled();
  });

  it("does not substitute a different project's page or open broken HTML for a missing delivery", async () => {
    request.mockResolvedValueOnce({ artifacts: [{ ...page, project_path: "/work/b" }] });
    show('<link href="../base.css" rel="stylesheet">');
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("The page could not be opened."));
    expect(request).toHaveBeenCalledOnce();
    expect(browser.openHtml).not.toHaveBeenCalled();
    expect(browser.open).not.toHaveBeenCalled();
  });

  it.each(["chat", "project", "file"])("ignores an artifact list arriving after changing the %s", async (change) => {
    let finish!: () => void;
    request.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve({ artifacts: [page] }); }));
    show();
    await waitFor(() => expect(request).toHaveBeenCalledOnce());
    if (change === "chat") navigate("b");
    if (change === "project") useStore.setState({ conv: { conversation: { id: "a", project: "b" } } as never });
    if (change === "file") useFileSelection.setState({ path: "other.html" });
    await act(async () => finish());
    expect(request).toHaveBeenCalledOnce();
    expect(browser.open).not.toHaveBeenCalled();
    expect(useStore.getState().toast).toBeUndefined();
  });
});

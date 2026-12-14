import { describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { useWorkspace } from "../store";
import { useBrowser } from "./history";
import type { Job } from "@/contract";
import { deliveredPage, showPage, stopLivePage } from "./delivered";

const job = (id: string, status: Job["status"], finished: number, url?: string) =>
  ({ id, status, finished_at: finished, delivery: url ? { summary: "", files: [], commands: [], checks: [], open_url: url } : null }) as unknown as Job;

describe("deliveredPage", () => {
  const live = (id: string) => `/earendel/artifacts/${id}/live`;
  const A = "a".repeat(32), B = "b".repeat(32);

  it("is the newest delivered page since the chat was shown: its artifact, from the host's live route (1.15.3)", () => {
    const jobs = [job("j3", "running", 0), job("j2", "delivered", 50, live(B)), job("j1", "delivered", 40, live(A))];
    expect(deliveredPage(jobs, 10)).toEqual({ job: "j2", artifact: B });
  });

  it("never an older page, a failed job, one without a page or an open_url that is not the live route", () => {
    expect(deliveredPage([job("j1", "delivered", 5, live(A))], 10)).toBeNull();
    expect(deliveredPage([job("j1", "failed", 50, live(A))], 10)).toBeNull();
    expect(deliveredPage([job("j1", "delivered", 50)], 10)).toBeNull();
    expect(deliveredPage([job("j1", "delivered", 50, "http://127.0.0.1:8/")], 10)).toBeNull();
  });
});

describe("stopLivePage", () => {
  it("asks the host to stop the page it serves, as Swift's Browser does when it closes", async () => {
    const request = vi.fn(() => Promise.resolve(undefined));
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
    await stopLivePage();
    expect(request).toHaveBeenCalledWith("POST", "/artifacts/live/stop");
  });
});

describe("showPage", () => {
  it("shows the address in the Browser panel, opened on its tab (no shell browser)", () => {
    useBrowser.setState({ url: "http://127.0.0.1:8/", back: [], forward: [] });
    useWorkspace.setState({ open: false });
    showPage("http://127.0.0.1:9/index.html");
    expect(useBrowser.getState()).toMatchObject({ url: "http://127.0.0.1:9/index.html", back: ["http://127.0.0.1:8/"] });
    expect(useWorkspace.getState().open).toBe(true);
    expect(useWorkspace.getState().tabs.selected).toBe("browser");
  });
});

describe("another chat shown", () => {
  it("closes the Browser and its expanded view, which showed the last chat's project", async () => {
    const { renderHook } = await import("@testing-library/react");
    const { useStore } = await import("@/state/store");
    const { openSection, useWorkspace, toggleExpanded } = await import("../store");
    const { useLeaveChatPage } = await import("./delivered");
    const conv = (id: string) => ({ conversation: { id } }) as never;
    useStore.setState({ conv: conv("c1") });
    const hook = renderHook(() => useLeaveChatPage());
    openSection("browser");
    toggleExpanded();
    expect(useWorkspace.getState().tabs.open).toContain("browser");
    useStore.setState({ conv: null });
    hook.rerender();
    expect(useWorkspace.getState().tabs.open).not.toContain("browser");
    expect(useWorkspace.getState().expanded).toBe(false);
  });
});

describe("a page to show in another chat (B9)", () => {
  it("opens once that chat is the one shown, after the Browser of the chat before closed", async () => {
    // Artifacts › Live preview of another chat's page: it opened beside the chat that happened to be open.
    const { cleanup, renderHook } = await import("@testing-library/react");
    cleanup(); // the hook of the test before, still mounted, would close this chat's Browser too
    const { useStore } = await import("@/state/store");
    const { openSection, useWorkspace } = await import("../store");
    const { useLeaveChatPage, whenChatShown } = await import("./delivered");
    const conv = (id: string) => ({ conversation: { id } }) as never;
    const request = vi.fn(() => Promise.resolve());
    useStore.setState({ conv: conv("c1"), api: { host: () => ({ request }) } as unknown as ChatApi });
    const hook = renderHook(() => useLeaveChatPage());
    openSection("browser");
    const order: string[] = [];
    whenChatShown("c2", () => {
      order.push(useWorkspace.getState().tabs.open.includes("browser") ? "open over the old Browser" : "open");
      openSection("browser");
    });
    expect(order).toEqual([]);
    useStore.setState({ conv: conv("c2") });
    hook.rerender();
    expect(order).toEqual(["open"]);
    expect(useWorkspace.getState().tabs.open).toContain("browser");
    // The host already serves the new page (its live preview replaced the old one): a stop would end it.
    expect(request).not.toHaveBeenCalled();
    // Asked for the chat already shown: at once.
    whenChatShown("c2", () => order.push("now"));
    expect(order).toEqual(["open", "now"]);
    // Another chat shown first: the request is dropped, never run later in a chat the person opens again.
    whenChatShown("c3", () => order.push("stale"));
    useStore.setState({ conv: conv("c1") });
    hook.rerender();
    useStore.setState({ conv: conv("c3") });
    hook.rerender();
    expect(order).toEqual(["open", "now"]);
  });
});

describe("a page to show in another chat, through the store's loading step (B12)", () => {
  it("the chat shown passes through none while it loads: the page waiting for it is not stopped there", async () => {
    // rc.17 walk: Artifacts › Live preview of Weather notes from Hello page left the Browser white. Choosing a
    // chat sets `conv` to null first (store `select`); that step stopped the host's one live page, the preview.
    const { cleanup, renderHook } = await import("@testing-library/react");
    cleanup();
    const { useStore } = await import("@/state/store");
    const { openSection } = await import("../store");
    const { useLeaveChatPage, whenChatShown } = await import("./delivered");
    const conv = (id: string) => ({ conversation: { id } }) as never;
    const request = vi.fn(() => Promise.resolve());
    useStore.setState({ conv: conv("c1"), api: { host: () => ({ request }) } as unknown as ChatApi });
    const hook = renderHook(() => useLeaveChatPage());
    openSection("browser");
    const opened = vi.fn();
    whenChatShown("c2", opened);
    useStore.setState({ conv: null });
    hook.rerender();
    useStore.setState({ conv: conv("c2") });
    hook.rerender();
    expect(opened).toHaveBeenCalledOnce();
    expect(request).not.toHaveBeenCalledWith("POST", "/artifacts/live/stop");
  });

  it("leaving a chat with nothing waiting still stops its page, at the loading step", async () => {
    const { cleanup, renderHook } = await import("@testing-library/react");
    cleanup();
    const { useStore } = await import("@/state/store");
    const { openSection } = await import("../store");
    const { useLeaveChatPage } = await import("./delivered");
    const conv = (id: string) => ({ conversation: { id } }) as never;
    const request = vi.fn(() => Promise.resolve());
    useStore.setState({ conv: conv("c1"), api: { host: () => ({ request }) } as unknown as ChatApi });
    const hook = renderHook(() => useLeaveChatPage());
    openSection("browser");
    useStore.setState({ conv: null });
    hook.rerender();
    expect(request).toHaveBeenCalledWith("POST", "/artifacts/live/stop");
  });
});

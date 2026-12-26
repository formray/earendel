import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { onCommand, runCommand } from "@/frame/shell";
import { showLive } from "@/pages/artifacts/live";
import { answerLink, deliveredPageId, followAnswerLink, livePath, openDeliveredPage } from "./answerLinks";
import type { ConvState } from "./conversation";
import { navigate } from "./route";
import { useStore } from "./store";

const ID = "0123456789abcdef0123456789abcdef";

describe("the host's links in an answer (N7.5)", () => {
  const offs: (() => void)[] = [];
  afterEach(() => offs.splice(0).forEach((off) => off()));

  it("knows the page's «Open» and «Review or undo», on the page's own origin only", () => {
    expect(answerLink(`/earendel/open-page?id=${ID}&name=index.html`)).toEqual({ kind: "page", id: ID });
    expect(answerLink("/earendel/open-undo")).toEqual({ kind: "undo" });
    expect(answerLink(`${location.origin}/earendel/open-undo`)).toEqual({ kind: "undo" });
    expect(answerLink("https://example.com/earendel/open-undo")).toBeNull();
    expect(answerLink("/earendel/open-undo/x")).toBeNull();
    expect(answerLink("https://example.com/docs")).toBeNull();
    expect(answerLink(undefined)).toBeNull();
  });

  it("reads a job's open_url as the host's live route of an artifact (contract 1.15.3)", () => {
    expect(deliveredPageId(`/earendel/artifacts/${ID}/live`)).toBe(ID);
    expect(deliveredPageId("http://127.0.0.1:52011/")).toBeNull();
    expect(deliveredPageId(`/earendel/artifacts/${ID}/live/x`)).toBeNull();
    expect(deliveredPageId(null)).toBeNull();
  });

  it("takes only 32 lowercase hex digits as a page id (the id goes into a host path)", () => {
    expect(answerLink(`/earendel/open-page?id=${ID.toUpperCase()}`)).toBeNull();
    expect(answerLink("/earendel/open-page?id=../../settings")).toBeNull();
    expect(answerLink(`/earendel/open-page?id=${ID}0`)).toBeNull();
  });

  it("«Review or undo» asks for the review of the shown chat's job", () => {
    const undo = vi.fn();
    offs.push(onCommand("undo-job", undo));
    followAnswerLink({ kind: "undo" });
    expect(undo).toHaveBeenCalledOnce();
  });

  it("«Open» asks the host to serve the page and opens its loopback address in the Browser", async () => {
    const request = vi.fn(() => Promise.resolve({ url: "http://127.0.0.1:52011/" }));
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
    const open = vi.fn();
    offs.push(onCommand("open-url", open));
    followAnswerLink({ kind: "page", id: ID });
    await vi.waitFor(() => expect(open).toHaveBeenCalledWith("http://127.0.0.1:52011/"));
    expect(request).toHaveBeenCalledWith("POST", `/artifacts/${ID}/live`);
  });

  it("«Open» after Artifacts' live preview: the preview's view closing does not stop the page just asked for (B12)", async () => {
    // The host keeps one live page: «Open» replaced the preview, and `live/stop` would end the new page.
    const stop = vi.fn(async () => undefined);
    showLive("http://127.0.0.1:52011/preview/index.html", stop);
    const request = vi.fn(() => Promise.resolve({ url: "http://127.0.0.1:52012/delivered/index.html" }));
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
    const open = vi.fn();
    offs.push(onCommand("open-url", open));
    followAnswerLink({ kind: "page", id: ID });
    await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());
    window.dispatchEvent(new CustomEvent("earendel:browser-closed", { detail: { url: "http://127.0.0.1:52011/preview/index.html" } }));
    expect(stop).not.toHaveBeenCalled();
  });

  it("the default browser only when no panel takes the address (the fallback is registered first)", () => {
    const outside = vi.spyOn(window, "open").mockReturnValue(null);
    runCommand("open-url", "http://127.0.0.1:52011/");
    expect(outside).toHaveBeenCalledWith("http://127.0.0.1:52011/", "_blank", "noopener,noreferrer");
    outside.mockClear();
    const panel = vi.fn();
    offs.push(onCommand("open-url", panel));
    runCommand("open-url", "http://127.0.0.1:52011/");
    expect(panel).toHaveBeenCalledOnce();
    expect(outside).not.toHaveBeenCalled();
    outside.mockRestore();
  });

  it("opens nothing the host returns off the loopback, and says so", async () => {
    const request = vi.fn(() => Promise.resolve({ url: "https://example.com/" }));
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi, toast: undefined });
    const open = vi.fn();
    offs.push(onCommand("open-url", open));
    followAnswerLink({ kind: "page", id: ID });
    await vi.waitFor(() => expect(useStore.getState().toast?.text).toBe("The page could not be opened."));
    expect(open).not.toHaveBeenCalled();
  });
});

describe("waiting for a delivered page", () => {
  const chat = (id: string) => ({ conversation: { id } }) as ConvState;
  const url = "http://127.0.0.1:52011/first/";

  function start(destination = "a") {
    let resolve!: (value: { url: string }) => void;
    let reject!: (error: Error) => void;
    const pending = new Promise<{ url: string }>((ok, fail) => { resolve = ok; reject = fail; });
    const request = vi.fn().mockReturnValueOnce(pending);
    navigate(destination);
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi, activeId: "a", conv: chat("a"), toast: undefined });
    const open = vi.fn();
    const off = onCommand("open-url", open);
    return { request, open, off, resolve, reject, first: openDeliveredPage(ID) };
  }

  afterEach(() => {
    navigate(null);
    useStore.setState({ activeId: null, conv: null, api: null });
  });

  it("requests only the delegated preview of the current chat, never the generic project server", async () => {
    const owner = "e".repeat(32);
    navigate(owner);
    const request = vi.fn().mockResolvedValue({ url, server: false });
    useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi, activeId: owner, conv: chat(owner) });
    const open = vi.fn();
    const off = onCommand("open-url", open);
    try {
      await openDeliveredPage({ delegated: true, current: () => true, resolve: async () => ID });
      expect(request).toHaveBeenCalledExactlyOnceWith("POST", `/artifacts/${ID}/delegated/${owner}`);
      expect(open).toHaveBeenCalledExactlyOnceWith(url);
    } finally { off(); }
  });

  it.each(["loaded", "route only", "route already ahead", "active id only", "conversation only", "away and back"])("does not show A after switching chats (%s)", async (step) => {
    const { open, off, first, resolve, request } = start(step === "route already ahead" ? "b" : "a");
    if (step === "loaded" || step === "route only" || step === "away and back") navigate("b");
    if (step === "loaded") useStore.setState({ activeId: "b", conv: chat("b") });
    if (step === "active id only") useStore.setState({ activeId: "b" });
    if (step === "conversation only") useStore.setState({ conv: chat("b") });
    if (step === "away and back") navigate("a");
    resolve({ url });
    await first;
    off();
    expect(open).not.toHaveBeenCalled();
    // A stale selection should not replace the live page. Never issue a global stop.
    expect(request).toHaveBeenCalledTimes(step === "route already ahead" ? 0 : 1);
  });

  it("only opens the last page requested in the same chat, even if it arrives first", async () => {
    const { open, off, first, resolve, request } = start();
    const second = "http://127.0.0.1:52012/second/";
    request.mockResolvedValueOnce({ url: second });
    await openDeliveredPage("b".repeat(32));
    resolve({ url });
    await first;
    off();
    expect(open.mock.calls).toEqual([[second]]);
  });

  it("does not report a late error in a different chat", async () => {
    const { off, first, reject } = start();
    navigate("b");
    reject(new Error("offline"));
    await first;
    off();
    expect(useStore.getState().toast).toBeUndefined();
  });
});

describe("livePath", () => {
  it("keeps the static preview's secret segment and drops none on the project's own server", () => {
    const secret = new URL("http://127.0.0.1:52011/0123456789abcdef0123456789abcdef/public/index.html");
    expect(livePath(secret, "/api/count")).toBe("http://127.0.0.1:52011/0123456789abcdef0123456789abcdef/api/count");
    const own = new URL("http://127.0.0.1:52012/");
    expect(livePath(own, "/game?level=2", true)).toBe("http://127.0.0.1:52012/game?level=2");
    expect(livePath(own, "/", true)).toBe("http://127.0.0.1:52012/");
  });
});

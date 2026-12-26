import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, expect, it, vi } from "vitest";
import { ChatApi } from "@/api/client";
import { Toast } from "@/frame/Toast";
import { useStore } from "@/state/store";
import { FileCard } from "./FileCard";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const sample = "%PDF-1.4\n%%EOF\n";
function stubPdf(body: string, type = "application/pdf", status = 200) {
  const fetch = vi.fn(async () => new Response(body, { status, headers: { "Content-Type": type, "Content-Security-Policy": "sandbox" } }));
  const create = vi.fn((_blob: Blob) => "blob:http://127.0.0.1:47481/pdf");
  const revoke = vi.fn();
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL(blob: Blob) { return create(blob); }
    static revokeObjectURL(url: string) { revoke(url); }
  });
  return { fetch, create, revoke };
}

it("distinguishes preview and completion and ignores unrelated downloads and private paths", async () => {
  const { fetch, create, revoke } = stubPdf(sample);
  const request = vi.fn().mockResolvedValue({});
  const api = new ChatApi({ base: "http://127.0.0.1:47481/earendel/chat/v1", token: "session" });
  vi.spyOn(api, "host").mockReturnValue({ request } as unknown as ChatApi);
  useStore.setState({ api });
  const given = { attachment_id: "doc1", name: "private.pdf", media_type: "application/pdf", size: sample.length };
  render(<Tooltip.Provider><Toast /><FileCard id="doc1" message="reply" given={given} /></Tooltip.Provider>);
  expect(request).not.toHaveBeenCalled();
  const link = screen.getByRole("link", { name: "Download" });
  link.addEventListener("click", (e) => e.preventDefault());
  fireEvent.click(link);
  const finish = (url: string, success: boolean) => act(() => {
    window.dispatchEvent(new CustomEvent("earendel:download", { detail: { success, url } }));
  });
  finish(api.contentUrl("other", true), true);
  expect(request).toHaveBeenCalledTimes(1);
  finish(api.contentUrl("doc1", true), false);
  expect(fetch).not.toHaveBeenCalled();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Open" })));
  expect(fetch).toHaveBeenCalledWith(api.contentUrl("doc1"), expect.objectContaining({ method: "GET", headers: { Authorization: "Bearer session" } }));
  const frame = within(screen.getByRole("dialog")).getByTitle("private.pdf");
  expect(frame.getAttribute("src")).toBe("blob:http://127.0.0.1:47481/pdf");
  expect(create.mock.calls[0]?.[0].type).toBe("application/pdf");
  expect(request).toHaveBeenCalledTimes(3);
  fireEvent.load(frame);
  expect(request.mock.calls.map(([, , body]) => body)).toEqual(
    [["download", "requested"], ["download", "error"], ["reopen", "requested"], ["reopen", "loaded"]].map(([kind, outcome]) =>
      ({ id: "reply", attachment_id: "doc1", kind, outcome })),
  );
  expect(JSON.stringify(request.mock.calls)).not.toContain("private");
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(revoke).toHaveBeenCalledWith("blob:http://127.0.0.1:47481/pdf");
});

it.each([
  ["refusal", sample, "application/pdf", 403, sample.length],
  ["other MIME", sample, "text/html", 200, sample.length],
  ["false PDF", "<html>", "application/pdf", 200, 6],
  ["partial response", sample, "application/pdf", 200, 220],
] as const)("never embeds or records a loaded frame on %s", async (_why, body, type, status, size) => {
  const { create } = stubPdf(body, type, status);
  const api = new ChatApi({ base: "/earendel/chat/v1" });
  const request = vi.fn().mockResolvedValue({});
  vi.spyOn(api, "host").mockReturnValue({ request } as unknown as ChatApi);
  useStore.setState({ api });
  const given = { attachment_id: "doc1", name: "private.pdf", media_type: "application/pdf", size };
  render(<Tooltip.Provider><FileCard id="doc1" message="reply" given={given} /></Tooltip.Provider>);
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Open" })));
  expect(create).not.toHaveBeenCalled();
  expect(within(screen.getByRole("dialog")).queryByTitle("private.pdf")).toBeNull();
  expect(screen.getByText("The preview is not available.")).toBeTruthy();
  expect(request.mock.calls.map(([, , body]) => body.outcome)).toEqual(["requested", "error"]);
});

const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

async function nativePdf(reply: (page: number) => unknown) {
  vi.stubGlobal("earendelShell", {});
  const api = new ChatApi({ base: "http://127.0.0.1:47481/earendel/chat/v1", token: "session" });
  useStore.setState({ api });
  const calls: [string, string, { id: string; page?: number; outcome?: string }][] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    const body = JSON.parse(String(init.body));
    calls.push([String(init.method), url, body]);
    if (url.endsWith("/preview/pdf")) {
      expect(init.headers).toMatchObject({ Authorization: "Bearer session" });
      return new Response(JSON.stringify(reply(body.page)));
    }
    return new Response("{}");
  });
  const given = { attachment_id: "doc1", name: "private.pdf", media_type: "application/pdf", size: 4532 };
  render(<Tooltip.Provider><FileCard id="doc1" message="reply" given={given} /></Tooltip.Provider>);
  expect(calls).toHaveLength(0);
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Open" })));
  const outcomes = () => calls.filter(([, path]) => path.endsWith("/diagnostics/file")).map(([, , body]) => body.outcome);
  const pages = () => calls.filter(([, path]) => path.endsWith("/preview/pdf"));
  expect(document.querySelector("iframe")).toBeNull();
  expect(pages()).toEqual([["POST", "http://127.0.0.1:47481/earendel/preview/pdf", { id: "doc1", page: 1 }]]);
  expect(JSON.stringify(calls)).not.toContain("private");
  return { outcomes, pages };
}

it("uses the Mac's PDF renderer and records just the first image load while navigating", async () => {
  const { outcomes, pages } = await nativePdf((page) => ({ ok: true, page, pages: 2, png }));
  const previous = () => screen.getByRole("button", { name: "Previous page" }) as HTMLButtonElement;
  const next = () => screen.getByRole("button", { name: "Next page" }) as HTMLButtonElement;
  const first = screen.getByRole("img", { name: "private.pdf, page 1 of 2" });
  expect(first.getAttribute("src")).toBe("data:image/png;base64," + png);
  expect(screen.getByText("Page 1 of 2")).toBeTruthy();
  expect(outcomes()).toEqual(["requested"]);
  fireEvent.load(first);
  expect(outcomes()).toEqual(["requested", "loaded"]);
  expect(previous().disabled).toBe(true);
  await act(async () => fireEvent.click(next()));
  expect(screen.getByText("Page 2 of 2")).toBeTruthy();
  fireEvent.load(screen.getByRole("img", { name: "private.pdf, page 2 of 2" }));
  expect(next().disabled).toBe(true);
  await act(async () => fireEvent.click(previous()));
  fireEvent.load(screen.getByRole("img", { name: "private.pdf, page 1 of 2" }));
  expect(pages().map(([, , body]) => body.page)).toEqual([1, 2, 1]);
  expect(outcomes()).toEqual(["requested", "loaded"]);
});

it("reports a failed image decode and omits navigation for one page", async () => {
  const { outcomes } = await nativePdf(() => ({ ok: true, page: 1, pages: 1, png }));
  expect(screen.queryByRole("button", { name: "Next page" })).toBeNull();
  fireEvent.error(screen.getByRole("img"));
  expect(screen.getByRole("alert").textContent).toBe("The preview is not available.");
  expect(outcomes()).toEqual(["requested", "error"]);
});

it.each([
  { ok: false },
  { ok: true, page: 2, pages: 2, png },
  { ok: true, page: 1, pages: 0, png },
  { ok: true, page: 1, pages: 1, png: "https://example.test" },
])("rejects a failed or mismatched native preview %#", async (response) => {
  const { outcomes } = await nativePdf(() => response);
  expect(screen.queryByRole("img")).toBeNull();
  expect(screen.getByRole("alert").textContent).toBe("The preview is not available.");
  expect(outcomes()).toEqual(["requested", "error"]);
});

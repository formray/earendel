import { describe, expect, it, vi } from "vitest";
import { EventStream } from "./stream";

function body(text: string, hold = false): Response {
  const enc = new TextEncoder();
  return new Response(
    new ReadableStream({
      start(c) {
        c.enqueue(enc.encode(text));
        if (!hold) c.close();
      },
    }),
    { status: 200, headers: { "Content-Type": "text/event-stream" } },
  );
}
const ev = (seq: number) => `id: ${seq}\nevent: x\ndata: {"seq":${seq},"type":"x","at":1,"data":{}}\n\n`;

describe("EventStream", () => {
  it("reconnects after the stream ends and resumes after the last seq it saw", async () => {
    const calls: { url: string; headers: Record<string, string> }[] = [];
    const responses = [body(`event: hello\ndata: {"type":"hello","at":1,"data":{"protocol":"1.0.2","seq":0}}\n\n${ev(1)}${ev(2)}`), body(ev(3), true)];
    const fetcher = vi.fn(async (url: string, init: RequestInit) => {
      calls.push({ url, headers: init.headers as Record<string, string> });
      return responses.shift() ?? body("", true);
    });
    const seen: number[] = [];
    const s = new EventStream({
      url: "/s",
      after: 0,
      token: "t",
      fetcher: fetcher as unknown as typeof fetch,
      retryMs: () => 1,
      onEvent: (e) => {
        if (e.seq != null) seen.push(e.seq);
      },
    });
    s.start();
    await vi.waitFor(() => expect(seen).toEqual([1, 2, 3]));
    s.stop();
    expect(calls[0]?.url).toBe("/s?after=0");
    expect(calls[1]?.url).toBe("/s?after=2");
    expect(calls[1]?.headers["Last-Event-ID"]).toBe("2");
    expect(calls[0]?.headers["Authorization"]).toBe("Bearer t");
  });

  it("reports retrying on a failed connection and keeps trying", async () => {
    let n = 0;
    const fetcher = vi.fn(async () => {
      n++;
      if (n < 3) throw new TypeError("network");
      return body(ev(1), true);
    });
    const states: string[] = [];
    const seen: number[] = [];
    const s = new EventStream({
      url: "/s", after: 0, fetcher: fetcher as unknown as typeof fetch, retryMs: () => 1,
      onEvent: (e) => { if (e.seq != null) seen.push(e.seq); },
      onStatus: (st) => states.push(st),
    });
    s.start();
    await vi.waitFor(() => expect(seen).toEqual([1]));
    s.stop();
    expect(states).toContain("retrying");
    expect(states.at(-1)).toBe("closed");
  });

  it("does not reconnect after a 401/404 (the caller decides)", async () => {
    const fetcher = vi.fn(async () => new Response("{}", { status: 404 }));
    const statuses: string[] = [];
    const s = new EventStream({ url: "/s", after: 0, fetcher: fetcher as unknown as typeof fetch, retryMs: () => 1, onEvent: () => {}, onStatus: (x) => statuses.push(x) });
    s.start();
    await vi.waitFor(() => expect(statuses).toContain("failed"));
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("opens live (no after) when asked, then resumes after hello's seq", async () => {
    const urls: string[] = [];
    const responses = [body(`event: hello\ndata: {"type":"hello","at":1,"data":{"protocol":"1.0.2","seq":17}}\n\n`), body("", true)];
    const fetcher = vi.fn(async (url: string) => { urls.push(url); return responses.shift() ?? body("", true); });
    const s = new EventStream({ url: "/s", after: null, fetcher: fetcher as unknown as typeof fetch, retryMs: () => 1, onEvent: () => {} });
    s.start();
    await vi.waitFor(() => expect(urls).toHaveLength(2));
    s.stop();
    expect(urls).toEqual(["/s", "/s?after=17"]);
  });

  it("can restart from a new seq (after a snapshot reload)", async () => {
    const urls: string[] = [];
    const fetcher = vi.fn(async (url: string) => { urls.push(url); return body("", true); });
    const s = new EventStream({ url: "/s", after: 0, fetcher: fetcher as unknown as typeof fetch, retryMs: () => 1, onEvent: () => {} });
    s.start();
    await vi.waitFor(() => expect(urls).toHaveLength(1));
    s.restart(40);
    await vi.waitFor(() => expect(urls).toHaveLength(2));
    s.stop();
    expect(urls[1]).toBe("/s?after=40");
  });
});

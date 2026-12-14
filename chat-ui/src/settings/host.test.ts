import { renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { hostSend, useHostRead } from "./host";

// The real path of a refusal: the host's JSON body through ChatApi to the page's words.

const refuse = (status: number, body: unknown) => vi.fn(async () => new Response(JSON.stringify(body), { status }));

beforeEach(() => useStore.setState({ api: new ChatApi({ base: "/earendel/chat/v1", token: "t" }) }));
afterEach(() => vi.unstubAllGlobals());

const keep = (v: unknown) => v;

describe("useHostRead", () => {
  it("says in words that the engine is not answering, never the raw body", async () => {
    vi.stubGlobal("fetch", refuse(502, { reason: "engine_unavailable" }));
    const { result } = renderHook(() => useHostRead("/machine", keep));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.error).toBe("The engine is not answering yet: Earendel may still be starting it.");
  });

  it("gives the host's own sentence when it sent one", async () => {
    vi.stubGlobal("fetch", refuse(409, { detail: "The catalog is being refreshed." }));
    const { result } = renderHook(() => useHostRead("/models/catalog", keep));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.error).toBe("The catalog is being refreshed.");
  });
});

describe("hostSend", () => {
  it("gives the host's own reason and body for a refusal, and sends the headers asked for", async () => {
    const fetch = refuse(409, { reason: "memory_unavailable", detail: "free 1.2 GB now, 2.1 are needed" });
    vi.stubGlobal("fetch", fetch);
    const r = await hostSend("POST", "/verification/start", { profile: "quick" }, { "X-Earendel-Window": "w" });
    expect(r).toEqual({ ok: false, reason: "free 1.2 GB now, 2.1 are needed", missing: false, answer: { reason: "memory_unavailable", detail: "free 1.2 GB now, 2.1 are needed" }, status: 409 });
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/earendel/verification/start");
    expect(init.headers).toMatchObject({ "X-Earendel-Window": "w", Authorization: "Bearer t" });
  });

  it("reads with GET without a body (fetch refuses one)", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify({ repos: [] }), { status: 200 }));
    vi.stubGlobal("fetch", fetch);
    expect(await hostSend("GET", "/models/search?q=qwen")).toEqual({ ok: true, value: { repos: [] } });
    const [, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect([init.method, init.body]).toEqual(["GET", undefined]);
  });

  it("says when no answer came at all: the engine may still have done it", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("Load failed"))));
    const r = await hostSend("POST", "/models/use", { role: "light" });
    expect(r.ok ? undefined : r.status).toBe(0);
  });

  // 6a's 6cd6ddae1: ApiError carries the refusal's parsed body, whatever its length (gap D.1).
  it("keeps the reason of a refusal whose body is long", async () => {
    const detail = "x".repeat(400);
    vi.stubGlobal("fetch", refuse(409, { reason: "memory_unavailable", detail }));
    const r = await hostSend("POST", "/verification/start");
    expect(r.ok ? undefined : r.answer.reason).toBe("memory_unavailable");
  });
});

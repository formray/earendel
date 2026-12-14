import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, ChatApi } from "./client";

const answer = (status: number, body: string) => vi.fn(async () => new Response(body, { status }));
afterEach(() => vi.unstubAllGlobals());

describe("ChatApi", () => {
  it("keeps a refusal's whole body, parsed, however long (6b's D.1)", async () => {
    const detail = "x".repeat(400);
    vi.stubGlobal("fetch", answer(409, JSON.stringify({ reason: "memory_unavailable", detail })));
    const e = await new ChatApi({ base: "/earendel/chat/v1" }).request("POST", "/x").catch((x: unknown) => x);
    expect(e).toBeInstanceOf(ApiError);
    expect((e as ApiError).body).toEqual({ reason: "memory_unavailable", detail });
    expect((e as ApiError).status).toBe(409);
    // The host's older routes refuse with `{reason}`: it is the code and the message, never the raw JSON.
    expect([(e as ApiError).code, (e as ApiError).message]).toEqual(["memory_unavailable", "memory_unavailable"]);
  });

  it("gives the contract's error code and sentence, and no body when it was not JSON", async () => {
    vi.stubGlobal("fetch", answer(409, JSON.stringify({ error: { code: "busy", message: "The answer is still being written." } })));
    const e = (await new ChatApi({ base: "/b" }).request("POST", "/x").catch((x: unknown) => x)) as ApiError;
    expect([e.code, e.message]).toEqual(["busy", "The answer is still being written."]);
    vi.stubGlobal("fetch", answer(502, "Bad gateway"));
    const raw = (await new ChatApi({ base: "/b" }).request("GET", "/x").catch((x: unknown) => x)) as ApiError;
    expect([raw.code, raw.message, raw.body]).toEqual(["http_502", "Bad gateway", undefined]);
  });

  it("reaches the host's own routes one level above the chat API, with the same credentials", async () => {
    const f = answer(200, "{}");
    vi.stubGlobal("fetch", f);
    await new ChatApi({ base: "http://127.0.0.1:47321/earendel/chat/v1", token: "t" }).host().request("POST", "/verification/activity", undefined, { "X-Earendel-Window": "w" });
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://127.0.0.1:47321/earendel/verification/activity");
    expect(init.headers).toMatchObject({ Authorization: "Bearer t", "X-Earendel-Window": "w" });
  });
});

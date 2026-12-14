import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, ChatApi } from "@/api/client";
import { memoryApi } from "./api";

const view = { entries: [], pending: [], used: 0, limit: 1500, entry_limit: 300, cloud: false };

function stubFetch(status: number, body: unknown) {
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => vi.unstubAllGlobals());

describe("memory api", () => {
  const api = memoryApi(new ChatApi({ base: "/earendel/chat/v1", token: "t" }));

  it("sends each change to its route and answers the new view", async () => {
    const fetch = stubFetch(200, view);
    await api.view();
    await api.add("Uses fish");
    await api.edit("a/b", "Uses zsh");
    await api.confirm("p1");
    await api.remove("e1");
    await api.cloud(true);
    const calls = fetch.mock.calls.map(([url, init]) => [init?.method, url, init?.body]);
    expect(calls).toEqual([
      ["GET", "/earendel/memory", undefined],
      ["POST", "/earendel/memory/entries", '{"text":"Uses fish"}'],
      ["POST", "/earendel/memory/entries/a%2Fb", '{"text":"Uses zsh"}'],
      ["POST", "/earendel/memory/entries/p1/confirm", undefined],
      ["DELETE", "/earendel/memory/entries/e1", undefined],
      ["POST", "/earendel/memory/cloud", '{"on":true}'],
    ]);
  });

  it("lists and deletes what jobs learned", async () => {
    const fetch = stubFetch(200, { items: [] });
    await api.learned();
    await api.forget("l1");
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["GET", "/earendel/memory/learned"],
      ["DELETE", "/earendel/memory/learned/l1"],
    ]);
  });

  it("keeps the host's reason on a refusal", async () => {
    stubFetch(409, { reason: "full" });
    await expect(api.add("x")).rejects.toMatchObject({ status: 409, code: "full" } satisfies Partial<ApiError>);
  });
});

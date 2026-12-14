import { describe, expect, it } from "vitest";
import { ChatApi } from "@/api/client";
import { hostApi, WINDOW_ID } from "./host";

describe("the host's own routes", () => {
  it("keep the chat's session and drop the chat API's path", () => {
    const host = hostApi(new ChatApi({ base: "/earendel/chat/v1", token: "t" }));
    expect(host.base).toBe("/earendel");
    expect(host.endpoint.token).toBe("t");
    expect(hostApi(new ChatApi({ base: "http://127.0.0.1:47321/earendel/chat/v1/" })).base).toBe("http://127.0.0.1:47321/earendel");
  });

  it("name this window with one id", () => {
    expect(WINDOW_ID).toMatch(/^[0-9a-f-]{36}$/);
  });
});

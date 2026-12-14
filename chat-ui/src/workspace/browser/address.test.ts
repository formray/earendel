import { describe, expect, it } from "vitest";
import { browserUrl, frameSandbox, isLocalPage } from "./address";

describe("browserUrl", () => {
  it("follows today's address bar", () => {
    expect(browserUrl("http://127.0.0.1:8000/x")).toBe("http://127.0.0.1:8000/x");
    expect(browserUrl("github.com")).toBe("https://github.com");
    expect(browserUrl("localhost:3000")).toBe("http://localhost:3000");
    expect(new URL(browserUrl("web audio api")!).host).toBe("duckduckgo.com");
    expect(new URL(browserUrl("web audio api")!).searchParams.get("q")).toBe("web audio api");
    expect(browserUrl("   ")).toBeNull();
  });

  it("knows the pages on this Mac", () => {
    expect(isLocalPage("http://127.0.0.1:8000/index.html")).toBe(true);
    expect(isLocalPage("http://localhost:3000")).toBe(true);
    expect(isLocalPage("https://github.com")).toBe(false);
    expect(isLocalPage("not a url")).toBe(false);
  });
});

describe("frameSandbox", () => {
  const here = "http://127.0.0.1:47321";
  it("keeps a page served from the chat's own origin away from the chat (no allow-same-origin)", () => {
    expect(frameSandbox("http://127.0.0.1:47321/earendel/chat/v1/x/content", here)).not.toContain("allow-same-origin");
    expect(frameSandbox("/earendel/chat/v1/x/content", here)).not.toContain("allow-same-origin");
  });
  it("lets a page on another local port keep its own origin, with scripts", () => {
    const s = frameSandbox("http://localhost:8000/", here);
    expect(s).toContain("allow-same-origin");
    expect(s).toContain("allow-scripts");
  });
});

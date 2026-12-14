import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { shellRefusal } from "./refusals";

const t = (text: string, vars?: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (_, k: string) => String(vars?.[k] ?? ""));

describe("shellRefusal", () => {
  it("a fenced level without a project folder says where a terminal can open", () => {
    expect(shellRefusal(t, new ApiError(409, "no_project", "…"))).toBe("At the Protected and Ask levels a terminal opens only in a chat's project folder, and this chat has none yet.");
  });
  it("a shell the host cannot start or fence shows the host's reason", () => {
    expect(shellRefusal(t, new ApiError(503, "unavailable", "this host cannot fence a terminal"))).toBe("The terminal cannot open: this host cannot fence a terminal.");
  });
  it("anything else is the plain sentence", () => {
    expect(shellRefusal(t, new TypeError("fetch failed"))).toBe("I cannot open a terminal here.");
    expect(shellRefusal(t, new ApiError(500, "internal", ""))).toBe("I cannot open a terminal here.");
  });
});

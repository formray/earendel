import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { arcExport, arcFromFile, choices, heldChange, loosens, parseArc } from "./arc";

describe("Arc's settings", () => {
  it("reads the file as the host does: defaults, clamps and only known values", () => {
    const s = parseArc({ terminal_level: "wide", approval_mode: "risky", approval_minutes: 99, max_turns: 5, read_limit_kb: 64, personality: "rude", job_thinking: { a: "acceso", b: 3 } });
    expect(s.terminal_level).toBe("open");
    expect(s.approval_mode).toBe("risky");
    expect(s.approval_minutes).toBe(30);
    expect(s.max_turns).toBe(20);
    expect(s.read_limit_kb).toBe(64);
    expect(s.personality).toBe("");
    expect(s.redact_secrets).toBe(true);
    expect(s.max_helpers).toBe(4);
    expect(s.job_thinking).toEqual({ a: "acceso" });
  });

  it("keeps answers in a format in the chat unless the switch is off, as the host reads it (on by default, founder 2026-12-09)", () => {
    expect(parseArc({}).format_answers_in_chat).toBe(true);
    expect(parseArc({ format_answers_in_chat: false }).format_answers_in_chat).toBe(false);
    expect(parseArc({ format_answers_in_chat: "yes" }).format_answers_in_chat).toBe(true);
    expect(arcExport(parseArc({}))).not.toHaveProperty("format_answers_in_chat");
    expect(arcExport(parseArc({ format_answers_in_chat: false }))).toMatchObject({ format_answers_in_chat: false });
  });

  it("knows what loosens Arc's limits and what does not", () => {
    const now = parseArc({ terminal_level: "protected", approval_mode: "risky", allow_commands: ["ls"] });
    expect(loosens(now, { terminal_level: "open" })).toEqual(["terminal_level"]);
    expect(loosens(now, { terminal_level: "ask" })).toEqual([]);
    expect(loosens(now, { approval_mode: "never" })).toEqual(["approval_mode"]);
    expect(loosens(now, { approval_mode: "always" })).toEqual([]);
    expect(loosens(now, { allow_commands: [] })).toEqual([]);
    expect(loosens(now, { allow_commands: ["ls", "rm"] })).toEqual(["allow_commands"]);
    expect(loosens(now, { personality: "tecnica" })).toEqual([]);
  });

  it("finds the change the host holds until the person confirms it", () => {
    // As the host answers (contract 1.15.0): the sentence in `error.message`, the id beside it in the body.
    const held = { error: { code: "needs_confirmation", message: "Confirm in Earendel." }, change_id: "c-1", expires_at: 1767000000000 };
    expect(heldChange(new ApiError(409, "needs_confirmation", "Confirm in Earendel.", held))).toBe("c-1");
    expect(heldChange(new ApiError(409, "conflict", "", held))).toBeUndefined();
    expect(heldChange(new ApiError(400, "needs_confirmation", "", held))).toBeUndefined();
    expect(heldChange(new Error("offline"))).toBeUndefined();
  });

  it("splits each level into what a page may choose alone and what only the app confirms", () => {
    expect(choices("terminal_level", "protected")).toEqual({ alone: ["protected", "ask"], confirmed: ["open"] });
    expect(choices("terminal_level", "open")).toEqual({ alone: ["open", "protected", "ask"], confirmed: [] });
    expect(choices("approval_mode", "always")).toEqual({ alone: ["always"], confirmed: ["never", "risky"] });
  });

  it("exports only what differs from the defaults, as today, and never the allowed commands", () => {
    expect(arcExport(parseArc({}))).toEqual({});
    const a = parseArc({ personality: "tecnica", terminal_level: "ask", allow_commands: ["ls"], max_turns: 120, job_thinking: { "qwen3.8:27b": "acceso", x: "auto" } });
    expect(arcExport(a)).toEqual({ personality: "tecnica", terminal_level: "ask", max_turns: 120, job_thinking: { "qwen3.8:27b": "acceso" } });
  });

  it("reads a file's choices whole, checked as the host reads them, keeping this Mac's allowed commands", () => {
    const patch = arcFromFile({ personality: "calorosa", terminal_level: "wide", max_turns: 999, allow_commands: ["rm -rf /"] });
    expect(patch).not.toHaveProperty("allow_commands");
    expect(patch).toMatchObject({ personality: "calorosa", terminal_level: "open", max_turns: 200, approval_mode: "never", redact_secrets: true });
    expect(Object.keys(patch)).toHaveLength(Object.keys(parseArc({})).length - 1);
  });
});

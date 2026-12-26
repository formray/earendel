import { describe, expect, it } from "vitest";
import type { ModelChoice } from "@/contract";
import { answerModel, modelName, modelParts, nearestLevel, type NamedModel } from "./modelLabel";

const m = (id: string, name: string, slot?: string): ModelChoice => ({ id, name, slot, available: true, reasoning: [], vision: false, cloud: false }) as ModelChoice;

describe("the model an answer names (today's line under it)", () => {
  const list = [m("qwen3.6:35b-coding", "Inkling 2 Mini Q8", "heavy"), m("gemma4:12b", "Gemma 4 12B")];
  it("says the slot and the model that serves it, not the caller's name", () => {
    expect(answerModel("qwen3.6:35b-coding", list)).toBe("Arc Heavy · Inkling 2 Mini Q8");
  });
  it("names a model outside the slots by its name, and one the list lacks as stored", () => {
    expect(answerModel("gemma4:12b", list)).toBe("Gemma 4 12B");
    expect(answerModel("cloud/anthropic/x", list)).toBe("cloud/anthropic/x");
    expect(answerModel("x", undefined)).toBe("x");
  });
});

describe("Arc's levels by the model each holds (protocol 1.25.0)", () => {
  const heavy = { ...m("qwen3.6:35b-coding", "Inkling 2 Mini", "heavy"), label: "Arc Heavy", quant: "Q8_0" } as NamedModel;
  it("«label · name» with the quant shortened, as today's selector", () => {
    expect(modelName(heavy)).toBe("Arc Heavy · Inkling 2 Mini Q8");
    expect(modelName({ ...heavy, quant: "Q4_K_M" })).toBe("Arc Heavy · Inkling 2 Mini Q4_K_M");
    expect(answerModel("qwen3.6:35b-coding", [heavy])).toBe("Arc Heavy · Inkling 2 Mini Q8");
  });
  it("the menu's two lines: the level over the model", () => {
    expect(modelParts(heavy)).toEqual({ level: "Arc Heavy", model: "Inkling 2 Mini · Q8" });
  });
  it("a level whose model the engine does not name: its words alone, never twice", () => {
    const bare = m("qwen3.6:35b-coding", "Arc Heavy", "heavy");
    expect(modelName(bare)).toBe("Arc Heavy");
    expect(modelParts(bare)).toEqual({ level: null, model: "Arc Heavy" });
  });
  it("the engine down (host 1.45.2 sends name «Arc Light», no label, no quant): «Arc Light» once, however it is spelled", () => {
    const down = { id: "qwen3.5:9b", slot: "light", name: "Arc Light", available: false, reasoning: [], vision: false, cloud: false };
    expect(answerModel("qwen3.5:9b", [down])).toBe("Arc Light");
    expect(modelName({ ...down, name: "arc  light" })).toBe("arc  light");
    expect(modelName({ ...down, label: "Arc Light", name: "Arc Light " })).toBe("Arc Light ");
  });
});

describe("the reasoning level carried to the next model (thinking::nearest)", () => {
  const lv = (...ids: string[]) => ids.map((id) => ({ id, name: id }));
  const qwen38 = lv("spento", "low", "medium", "xhigh");
  const inkling = lv("spento", "low", "medium", "high", "max");
  const sw = lv("spento", "acceso");
  it("carries Off to the minimum of a mandatory effort menu without inventing a switch", () => {
    const required = lv("low", "medium", "high", "xhigh");
    expect(nearestLevel("spento", sw, required)).toBe("low");
    expect(nearestLevel("spento", sw, lv("acceso"))).toBeNull();
    expect(nearestLevel("spento", sw, lv("none", "low"))).toBe("none");
    expect(nearestLevel(null, sw, required)).toBeNull();
  });
  it("keeps the same id, and automatic stays automatic", () => {
    expect(nearestLevel("medium", qwen38, inkling)).toBe("medium");
    expect(nearestLevel("spento", inkling, sw)).toBe("spento");
    expect(nearestLevel(null, qwen38, inkling)).toBeNull();
  });
  it("takes the level at the same share of the way", () => {
    expect(nearestLevel("xhigh", qwen38, inkling)).toBe("max");
    expect(nearestLevel("max", inkling, qwen38)).toBe("xhigh");
    expect(nearestLevel("high", inkling, qwen38)).toBe("medium");
    expect(nearestLevel("low", inkling, sw)).toBe("acceso");
  });
  it("on, carried to a model with named efforts, is automatic; nothing to carry to, automatic", () => {
    expect(nearestLevel("acceso", sw, inkling)).toBeNull();
    expect(nearestLevel("spento", sw, [])).toBeNull();
    expect(nearestLevel("high", inkling, [])).toBeNull();
  });
});

it("keeps local aliases out of answers while the list loads and from incomplete model records", () => {
  expect(answerModel("qwen3.8:27b", undefined)).toBe("Arc Medium");
  expect(modelName(m("qwen3.5:9b", "qwen3.5:9b", "light"))).toBe("Arc Light");
});

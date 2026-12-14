import { describe, expect, it } from "vitest";
import type { ModelChoice } from "@/contract";
import { onModelChange } from "./selection";

const m = (id: string, defaults?: object): ModelChoice => ({ id, name: id, available: true, reasoning: [], vision: false, cloud: false, ...(defaults ? { defaults } : {}) }) as ModelChoice;
const now = { tools: ["web_fetch"], skills: ["old-skill"], filters: ["no-emoji"] };

describe("a model change fills the composer as today's setDefaults (Chat.svelte 1008, host-workspace 37ebd573c)", () => {
  it("takes the model's tools, skills and filters where it names them, each once, and sets web search when it says", () => {
    const models = [m("w", { tools: ["calc", "calc"], skills: ["plain-english"], filters: ["polite"], web_search: true })];
    expect(onModelChange(models, "w", now)).toEqual({ selection: { tools: ["calc"], skills: ["plain-english"], filters: ["polite"] }, web: true });
  });

  it("an empty list is none; tools or filters it does not name stay as they are; web search it does not name stays", () => {
    const models = [m("w", { tools: [], skills: [] }), m("n", { skills: ["x"], web_search: false })];
    expect(onModelChange(models, "w", now)).toEqual({ selection: { tools: [], skills: [], filters: ["no-emoji"] } });
    expect(onModelChange(models, "n", now)).toEqual({ selection: { tools: ["web_fetch"], skills: ["x"], filters: ["no-emoji"] }, web: false });
  });

  it("a model without defaults (Arc's, Auto, one the list does not carry) selects no skills and keeps the rest", () => {
    expect(onModelChange([m("light")], "light", now)).toEqual({ selection: { tools: ["web_fetch"], skills: [], filters: ["no-emoji"] } });
    expect(onModelChange([m("light")], null, now)).toEqual({ selection: { tools: ["web_fetch"], skills: [], filters: ["no-emoji"] } });
  });
});

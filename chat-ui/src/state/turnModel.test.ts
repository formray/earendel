import { describe, expect, it } from "vitest";
import type { ModelChoice, ModelList } from "@/contract";
import { useStore } from "./store";
import { chatTurnModel, sentModel, sentReasoning, turnModel } from "./turnModel";

const m = (id: string, available = true, cloud = false): ModelChoice => ({ id, name: id, available, reasoning: [], vision: false, cloud });
const list: ModelList = { default: "light", models: [m("light"), m("heavy"), m("big", false), m("cloud/listed", false, true)] } as ModelList;
const sent = (chosen: string | null) => sentModel(turnModel(list, chosen), chosen);

describe("the model a turn answers with (contract 1.15.4)", () => {
  it("is the chat's choice when the Mac has it", () => {
    expect(turnModel(list, "heavy")).toEqual({ kind: "chosen", model: list.models[1] });
    expect(sent("heavy")).toBe("heavy");
  });

  it("is the default, sent by name, for a listed model the Mac does not have (N7.10)", () => {
    expect(turnModel(list, "big")).toEqual({ kind: "default", model: list.models[0] });
    expect(sent("big")).toBe("light");
    expect(sent("cloud/listed")).toBe("light");
  });

  it("is the chat's own id, sent as it is, when the list does not carry it: the host decides (a Workspace model while Open WebUI's server is down runs on its base; an old import's name answers with the default)", () => {
    expect(turnModel(list, "gone:7b")).toEqual({ kind: "unlisted", id: "gone:7b" });
    expect(sent("gone:7b")).toBe("gone:7b");
    expect(sent("letter-writer")).toBe("letter-writer");
  });

  it("keeps a cloud choice the list does not carry, so the host's own answer is what shows", () => {
    expect(turnModel(list, "cloud/anthropic/x")).toEqual({ kind: "cloud", id: "cloud/anthropic/x" });
    expect(sent("cloud/anthropic/x")).toBe("cloud/anthropic/x");
  });

  it("sends no model when nothing is chosen, and the choice as it is before the list loads", () => {
    expect(sent(null)).toBeNull();
    expect(sentModel(turnModel(null, "gone:7b"), "gone:7b")).toBe("gone:7b");
  });

  it("edit, regenerate and continue use the same rule on the store's list", () => {
    useStore.setState({ models: list });
    expect(chatTurnModel("gone:7b")).toBe("gone:7b");
    expect(chatTurnModel("big")).toBe("light");
    expect(chatTurnModel("heavy")).toBe("heavy");
    expect(chatTurnModel(undefined)).toBeNull();
  });
});

describe("the reasoning level a turn is sent with", () => {
  const model = (ids: string[]) => ({ id: "m", reasoning: ids.map((id) => ({ id, name: id })) }) as unknown as ModelChoice;
  it("is the chosen level when the answering model has it, else Auto as its menu reads", () => {
    expect(sentReasoning({ kind: "chosen", model: model(["low", "high"]) }, "high")).toBe("high");
    expect(sentReasoning({ kind: "chosen", model: model(["none", "max"]) }, "high")).toBeNull();
    expect(sentReasoning({ kind: "default", model: model(["low"]) }, null)).toBeNull();
  });
  it("sends the minimum available effort for an old Off in a chat that now uses Muse", () => {
    const muse = model(["low", "medium", "high", "xhigh"]);
    expect(sentReasoning({ kind: "chosen", model: muse }, "spento")).toBe("low");
    expect(sentReasoning({ kind: "default", model: muse }, "off")).toBe("low");
    expect(sentReasoning({ kind: "chosen", model: muse }, "none")).toBe("low");
    expect(sentReasoning({ kind: "chosen", model: muse }, "medium")).toBe("medium");
    expect(sentReasoning({ kind: "chosen", model: muse }, null)).toBeNull();
    expect(sentReasoning({ kind: "chosen", model: { ...muse, cloud: true } }, "spento")).toBeNull();
    expect(sentReasoning({ kind: "chosen", model: model(["spento", "acceso"]) }, "spento")).toBe("spento");
  });
  it("is left as chosen where the levels are not known (no list yet, or a cloud model)", () => {
    expect(sentReasoning(null, "high")).toBe("high");
    expect(sentReasoning({ kind: "cloud", id: "cloud/x" }, "high")).toBe("high");
    expect(sentReasoning({ kind: "default", model: null }, "high")).toBe("high");
    expect(sentReasoning({ kind: "chosen", model: model([]) }, "high")).toBe("high");
  });
});


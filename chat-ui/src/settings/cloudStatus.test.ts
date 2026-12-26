import { describe, expect, it } from "vitest";
import { parseCloud } from "./cloud";
import { chipHelp, chipText, chosenCloud, cloudMenu } from "./cloudStatus";

// The status bar's cloud chip, with the engine answers of today's CloudCheck.swift. The chat's model is the
// one the composer chose (v1 `Conversation.model`), not the old per-chat map the bar used to read.

const off = { enabled: false, providers: {}, models: [], daily_budget_usd: 2, active: 0 };
const on = {
  enabled: true,
  daily_budget_usd: 2,
  active: 0,
  today: { spent_usd: 0.1234, calls: 3 },
  models: [
    { name: "cloud/anthropic/claude-sonnet-5-5", label: "Claude Sonnet 5.5", provider: "Anthropic" },
    { name: "cloud/chatgpt/gpt-test", label: "GPT Test", provider: "ChatGPT", plan: true },
  ],
  providers: { anthropic: { label: "Anthropic", enabled: true, has_key: true, models: [] } },
  chatgpt: { state: "connected", plan_usage: true, usage_url: "https://chatgpt.com/settings/usage" },
};
const sonnet = "cloud/anthropic/claude-sonnet-5-5";
const state = (v: object) => parseCloud(v)!;

describe("the status bar's cloud chip", () => {
  it("is hidden while the gate is off and nothing leaves the Mac, or without a gate", () => {
    expect(chipText(state(off), undefined, "en")).toBeNull();
    expect(chipText(parseCloud({ enabled: true }), undefined, "en")).toBeNull();
  });

  it("names the chat's cloud model and today's budget, or distinguishes a local model from a cloud delegation", () => {
    const s = state(on);
    expect(s.active === 0 && s.models.length === 2).toBe(true);
    expect(chipText(s, chosenCloud(s, sonnet), "it")).toBe("Cloud: Claude Sonnet 5.5 · Oggi 0,12 $ di 2,00 $");
    expect(chipText(s, chosenCloud(s, sonnet), "en")).toBe("Cloud: Claude Sonnet 5.5 · Today 0.12 $ of 2.00 $");
    expect(chosenCloud(s, "qwen3.5:9b")).toBeUndefined();
    expect(chipText(s, chosenCloud(s, null), "en")).toBe("On the Mac");
    expect(chipHelp(s, chosenCloud(s, sonnet), "it")).toContain("escono dal Mac verso Anthropic");
    expect(chipHelp(s, undefined, "en")).toBe("Arc uses a local model. If you approve a cloud delegation, the task and project files may leave your Mac.");
    expect(chipHelp(s, undefined, "it")).toBe("Arc usa un modello locale. Se autorizzi una delega nel cloud, l’incarico e i file del progetto possono uscire dal Mac.");
  });

  it("says data is leaving the Mac above everything else, even with the gate just turned off", () => {
    expect(chipText(state({ ...on, active: 1 }), undefined, "en")).toBe("Data leaving the Mac");
    expect(chipText(state({ ...off, active: 1 }), undefined, "it")).toBe("Dati in uscita dal Mac");
    expect(chipHelp(state({ ...off, active: 1 }), undefined, "en")).toBe("A request is on its way to the chosen cloud provider.");
  });

  it("speaks of the ChatGPT plan's limit, never of dollars, for a plan model", () => {
    const s = state(on);
    const plan = chosenCloud(s, "cloud/chatgpt/gpt-test");
    expect(plan).toMatchObject({ plan: true, label: "GPT Test" });
    expect(chipText(s, plan, "en")).toBe("ChatGPT: GPT Test · Uses your plan");
    expect(chipHelp(s, plan, "en")).toContain("ChatGPT › Settings › Usage");
    expect(chipHelp(s, plan, "en")).not.toContain("$");
  });

  it.each(["http://127.0.0.1:8000", "http://localhost/v1", "https://[::1]:8010/v1"])("describes the first hop for %s without promising privacy", base_url => {
    const name = "cloud/custom/example";
    const s = state({ ...on, models: [{ name, label: "Example", provider: "Custom" }], providers: { custom: { base_url } } });
    expect(chipText(s, chosenCloud(s, name), "en")).toBe("Local endpoint · Example");
    expect(chipHelp(s, chosenCloud(s, name), "en")).toContain("may forward");
    expect(cloudMenu(s, "it").at(-1)?.title).toContain("può inoltrare");
    expect(chipHelp(s, chosenCloud(s, sonnet), "en")).toContain("messages leave the Mac");
    expect(chipText({ ...s, active: 1 }, undefined, "en")).toContain("may leave");
  });

  it.each(["https://127.0.0.12", "https://localhost.example", "https://localhost@external.example", ""])("keeps the cloud warning for %s", base_url => {
    const name = "cloud/custom/example";
    const s = state({ ...on, models: [{ name, label: "Example", provider: "Custom" }], providers: { custom: { base_url } } });
    expect(chipHelp(s, chosenCloud(s, name), "en")).toContain("messages leave the Mac for Custom");
    expect(cloudMenu(s, "en").at(-1)?.title).toContain("leaves the Mac");
  });

  it("still names a cloud model the engine no longer lists, by its id", () => {
    const s = state(on);
    expect(chosenCloud(s, "cloud/chatgpt/gone")).toEqual({ name: "cloud/chatgpt/gone", label: "cloud/chatgpt/gone", provider: "", plan: true });
    expect(chipHelp(s, chosenCloud(s, "cloud/xai/grok"), "en")).toContain("messages leave the Mac for the provider");
  });
});

describe("the cloud chip's menu (CloudModels.swift `cloudMenuItems`)", () => {
  it("offers the Mac first, then each cloud model saying it leaves the Mac, the ChatGPT plan's under its own heading", () => {
    expect(cloudMenu(state(on), "en")).toEqual([
      { title: "On the Mac (Arc’s local model)", name: null, header: false },
      { title: "New empty project: Send authorizes the request and the files the model will produce for this job only.", name: null, header: true },
      { title: "Claude Sonnet 5.5 · Anthropic (cloud, leaves the Mac)", name: sonnet, header: false },
      { title: "In the cloud · ChatGPT", name: null, header: true },
      { title: "GPT Test (with your plan, leaves the Mac)", name: "cloud/chatgpt/gpt-test", header: false },
    ]);
  });

  it("has no ChatGPT heading without plan models, and only the Mac when there are no cloud models", () => {
    const anthropicOnly = state({ ...on, models: [on.models[0]] });
    expect(cloudMenu(anthropicOnly, "en").some((i) => i.title === "In the cloud · ChatGPT")).toBe(false);
    expect(cloudMenu(state(off), "it")).toEqual([{ title: "Sul Mac (modello locale di Arc)", name: null, header: false }]);
  });
});

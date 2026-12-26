import { describe, expect, it } from "vitest";
import { accountButton, accountProblem, accountText, addressValid, budgetFraction, budgetLine, chosenModels, offerLine, parseBudget, parseCloud, parseOffers, priceText, providerLine } from "./cloud";

// `GET /earendel/cloud` as the engine answers it (fields as CloudModels.swift reads them).
const answer = {
  enabled: true,
  daily_budget_usd: 2,
  today: { spent_usd: 0.5, calls: 3 },
  chatgpt: { state: "connected", email: "person@example.com", usage_url: "https://chatgpt.com/settings/usage" },
  providers: {
    openai: { label: "OpenAI", enabled: true, has_key: true, models: [{ id: "gpt-5.2", label: "GPT-5.2", input_per_mtok: 1.25, output_per_mtok: 10, long_from_tokens: 272000, long_factor: 2 }] },
    anthropic: { label: "Anthropic", enabled: false, has_key: false, models: [] },
    custom: { label: "Endpoint", enabled: true, has_key: false, base_url: "http://127.0.0.1:1234", models: [{ id: "qwen", label: "Qwen" }] },
    other: { label: "Not ours" },
  },
};
const cloud = parseCloud(answer)!;

describe("cloud providers", () => {
  it("reads the gate, the budget, the account and the providers in today's order", () => {
    expect([cloud.enabled, cloud.budget, cloud.spent, cloud.calls]).toEqual([true, 2, 0.5, 3]);
    expect(cloud.providers.map((p) => p.id)).toEqual(["anthropic", "openai", "custom"]);
    expect(cloud.chatgpt?.email).toBe("person@example.com");
    expect(parseCloud({ enabled: true })).toBeNull();
  });

  it("says the budget in the interface's numbers", () => {
    expect(budgetLine(cloud, "en")).toBe("Today 0.50 $ of 2.00 $ · 3 requests");
    expect(budgetLine({ ...cloud, calls: 1, spent: 1.5 }, "it")).toBe("Oggi 1,50 $ di 2,00 $ · 1 richiesta");
    expect(budgetFraction(cloud)).toBe(0.25);
    expect(budgetFraction({ ...cloud, budget: 0 })).toBe(1);
    expect([parseBudget("2,5"), parseBudget("2.50 $"), parseBudget("501"), parseBudget("-1"), parseBudget(""), parseBudget("two")]).toEqual([2.5, 2.5, undefined, undefined, undefined, undefined]);
  });

  it("never turns a misplaced dollar sign or a non-decimal string into a different budget", () => {
    expect(["$", "2$5", "0x20", "2e2"].map(parseBudget)).toEqual([undefined, undefined, undefined, undefined]);
    expect(["$ 0", "0,25", " 500 $"].map(parseBudget)).toEqual([0, 0.25, 500]);
  });

  it("says where the ChatGPT account stands and which button signs in", () => {
    expect(accountText(cloud.chatgpt, true, "en")).toBe("Connected as person@example.com. Chats can use your plan: it counts toward the plan’s limit, not the dollar budget.");
    expect(accountText(cloud.chatgpt, false, "en")).toMatch(/Turn on “Use cloud models” to choose them in the chat\.$/);
    expect(accountText({ ...cloud.chatgpt!, limitReached: true }, true, "en")).toBe("Usage limit reached as person@example.com: check it in ChatGPT › Settings › Usage.");
    expect(accountText({ state: "disconnected", error: "nonce", usageUrl: "", limitReached: false }, true, "en")).toBe("Use your ChatGPT Plus or Pro subscription in chats, without an API key. Last attempt: nonce.");
    expect(accountText(undefined, true, "en")).toBe("Not available with this model engine.");
    expect([accountButton(undefined), accountButton({ state: "connecting", usageUrl: "", limitReached: false }), accountButton(cloud.chatgpt)]).toEqual(["Continue with ChatGPT", "Try again", "Reconnect"]);
    expect([accountProblem(cloud.chatgpt), accountProblem({ state: "needs_sign_in", usageUrl: "", limitReached: false })]).toEqual([false, true]);
  });

  it("prices a model and sums up each provider's card", () => {
    expect(priceText(cloud.providers[1]!.models[0]!, "en")).toBe("1.25 $ / 10.00 $ per million tokens; ×2 from 272,000 prompt tokens");
    expect(priceText({ id: "x", label: "X" }, "en")).toBe("price missing: it will not be used");
    expect(providerLine(cloud.providers[0], "anthropic", true, "en")).toBe("No key");
    expect(providerLine(cloud.providers[1], "openai", true, "en")).toBe("GPT-5.2");
    expect(providerLine(cloud.providers[1], "openai", false, "en")).toBe("Use cloud models · Off");
    expect(providerLine({ ...cloud.providers[1]!, enabled: false }, "openai", true, "en")).toBe("GPT-5.2 · off");
    expect(providerLine(cloud.providers[2], "custom", true, "en")).toBe("http://127.0.0.1:1234 · Qwen");
    expect(providerLine(undefined, "custom", true, "en")).toBe("LM Studio, a proxy… · not set up");
  });

  it("reads the offers for a key, choosing the suggested ones the first time", () => {
    const { offers, first } = parseOffers({
      models: [
        { id: "claude-opus-5-5", label: "Claude Opus 5.5", about: "The most capable", input_per_mtok: 5, output_per_mtok: 25, price_known: true, default: true },
        { id: "claude-haiku-5-5", label: "Claude Haiku 5.5", input_per_mtok: 1, output_per_mtok: 5 },
        { id: "bad id!", input_per_mtok: 1, output_per_mtok: 1 },
        { id: "no-price" },
      ],
    })!;
    expect(first).toBe(true);
    expect(parseOffers({ models: [{ id: "a", input_per_mtok: 1, output_per_mtok: 1, chosen: true }, { id: "b", input_per_mtok: 1, output_per_mtok: 1, default: true }] })!.offers.map((o) => o.chosen)).toEqual([true, false]);
    expect(offers.map((o) => [o.id, o.chosen])).toEqual([["claude-opus-5-5", true], ["claude-haiku-5-5", false]]);
    expect(offerLine(offers[0]!, "en")).toBe("The most capable. 5.00 $ / 25.00 $ per million tokens (input / output). Recommended by the provider.");
    expect(offerLine(offers[1]!, "en")).toBe("1.00 $ / 5.00 $ per million tokens (input / output), cautious price.");
    expect(chosenModels(offers)).toEqual([{ id: "claude-opus-5-5", label: "Claude Opus 5.5" }]);
    expect(parseOffers({})).toBeUndefined();
  });

  it("says the engine's Italian description of a model in the page's language (CloudModels.swift `catalogText`)", () => {
    const { offers } = parseOffers({ models: [{ id: "claude-opus-4-1", about: "Generazione precedente di Opus.", input_per_mtok: 15, output_per_mtok: 75, price_known: true }] })!;
    expect(offerLine(offers[0]!, "en")).toBe("Previous generation of Opus. 15.00 $ / 75.00 $ per million tokens (input / output).");
    expect(offerLine(offers[0]!, "it").startsWith("Generazione precedente di Opus.")).toBe(true);
  });

  it("takes an endpoint on https, or plain http only on this Mac", () => {
    expect(["https://proxy.example.com", "http://127.0.0.1:1234", "http://localhost:8080", "http://example.com", "ftp://x"].map(addressValid)).toEqual([true, true, true, false, false]);
    expect(["http://[::1]:8000", "https://proxy.example.com/api", "http://localhost/api"].every(addressValid)).toBe(true);
    for (const bad of ["http://localhost.example", "http://127.0.0.12", "http://localhost@elsewhere", "http://localhost:90000", "https://", "https:///empty", "https://host?q", "https://host#a", "https://user@host", "https://a b"]) {
      expect(addressValid(bad), bad).toBe(false);
    }
  });
});

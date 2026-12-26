import { msg, translate, type Lang } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";
import { catalogText } from "./catalogText";

// Models › Cloud providers (CloudModels.swift, CloudSettingsView.swift, ProviderAccounts.swift,
// ProvidersPage.swift): the cloud gate, the daily budget, the ChatGPT plan and the providers with an
// API key or an address of one's own. Everything is read from `GET /earendel/cloud`; every write answers
// the whole new state. The engine decides; nothing here guesses a state.

export const CLOUD_PATH = "/cloud";

export type ChatGPTAccount = {
  /** `disconnected`, `connecting`, `connected`, `plan_disabled` or `needs_sign_in`. */
  state: string;
  email?: string;
  error?: string;
  usageUrl: string;
  limitReached: boolean;
};

export type CloudPrice = { id: string; label: string; input?: number; output?: number; longFrom?: number; longFactor?: number };
export type ProviderId = "anthropic" | "openai" | "xai" | "custom";
export type CloudProvider = { id: ProviderId; label: string; enabled: boolean; hasKey: boolean; models: CloudPrice[]; baseUrl: string };
/** A cloud model a chat can use (`models`, names `cloud/<provider>/<id>`); `plan`: answered with the ChatGPT plan. */
export type CloudChoice = { name: string; label: string; provider: string; plan: boolean };
export type CloudState = {
  enabled: boolean;
  budget: number;
  spent: number;
  calls: number;
  providerCalls?: number;
  estimatedCalls?: number;
  calculatedCalls?: number;
  /** Requests out to a provider now: data is leaving the Mac. */
  active: number;
  models: CloudChoice[];
  providers: CloudProvider[];
  chatgpt?: ChatGPTAccount;
};

export const PROVIDERS: ProviderId[] = ["anthropic", "openai", "xai", "custom"];

export function parseAccount(v: unknown): ChatGPTAccount | undefined {
  const o = obj(v);
  const state = str(o.state);
  if (!state) return undefined;
  const url = str(o.usage_url);
  return { state, email: str(o.email) || undefined, error: str(o.error), usageUrl: url?.startsWith("https://") ? url : "https://chatgpt.com/settings/usage", limitReached: num(o.limit_reached_at) !== undefined };
}

const callCount = (v: unknown) => typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : undefined;

/** The state, or null when the answer is not the cloud's (no `providers`). */
export function parseCloud(v: unknown): CloudState | null {
  const o = obj(v);
  if (o.providers === undefined) return null;
  const today = obj(o.today);
  const raw = obj(o.providers);
  return {
    enabled: bool(o.enabled) ?? false,
    budget: num(o.daily_budget_usd) ?? 0,
    spent: num(today.spent_usd) ?? 0,
    calls: callCount(today.calls) ?? 0,
    providerCalls: callCount(today.provider_calls),
    estimatedCalls: callCount(today.estimated_calls),
    calculatedCalls: callCount(today.calculated_calls),
    active: num(o.active) ?? 0,
    models: arr(o.models).flatMap((m) => {
      const x = obj(m);
      const name = str(x.name);
      if (!name?.startsWith("cloud/")) return [];
      return [{ name, label: str(x.label) ?? name, provider: str(x.provider) ?? "", plan: bool(x.plan) ?? name.startsWith("cloud/chatgpt/") }];
    }),
    chatgpt: parseAccount(o.chatgpt),
    providers: PROVIDERS.flatMap((id) => {
      if (raw[id] === undefined) return [];
      const p = obj(raw[id]);
      const models = arr(p.models).flatMap((m) => {
        const x = obj(m);
        const mid = str(x.id);
        return mid ? [{ id: mid, label: str(x.label) ?? mid, input: num(x.input_per_mtok), output: num(x.output_per_mtok), longFrom: num(x.long_from_tokens), longFactor: num(x.long_factor) }] : [];
      });
      return [{ id, label: str(p.label) ?? id, enabled: bool(p.enabled) ?? false, hasKey: bool(p.has_key) ?? false, models, baseUrl: str(p.base_url) ?? "" }];
    }),
  };
}

export const connected = (a?: ChatGPTAccount) => a?.state === "connected" || a?.state === "plan_disabled";
/** A provider is ready once its key (or, for an endpoint, its address) is saved. */
export const ready = (p?: CloudProvider) => (p?.id === "custom" ? !!p.baseUrl : !!p?.hasKey);

/** Settings show fractional cents. Compact amounts keep two decimals unless that would hide a tiny charge. */
export function dollars(v: number, lang: Lang, precise = false) {
  const format = new Intl.NumberFormat(lang, { minimumFractionDigits: 2, maximumFractionDigits: precise || v < 0.01 ? 10 : 2 });
  return v > 0 && v < 1e-9 ? `< ${format.format(1e-9)} $` : `${format.format(Math.max(0, v))} $`;
}

/** API spend only. Older engines do not identify how the amount was obtained. */
export function spendingSource(s: CloudState, lang: Lang) {
  if (s.spent <= 0) return undefined;
  if (s.estimatedCalls === undefined || s.calculatedCalls === undefined) return translate(lang, msg("Source unverified"));
  if (s.estimatedCalls > 0) return translate(lang, msg("Includes estimates"));
  if (s.calculatedCalls > 0 && s.providerCalls) return translate(lang, msg("Provider charges and token costs"));
  if (s.calculatedCalls > 0) return translate(lang, msg("Calculated from tokens"));
  return translate(lang, msg("Reported by the provider"));
}

/** «Today 0.12 $ of 2.00 $ · 3 requests». */
export function budgetLine(s: CloudState, lang: Lang) {
  const spent = dollars(s.spent, lang, true);
  const today = translate(lang, msg("Today {spent} of {budget}"), { spent, budget: dollars(s.budget, lang) });
  return s.calls === 1 ? translate(lang, msg("{today} · 1 request"), { today }) : translate(lang, msg("{today} · {n} requests"), { today, n: s.calls });
}

export const budgetFraction = (s: CloudState) => (s.budget > 0 ? Math.min(1, Math.max(0, s.spent / s.budget)) : 1);

/** The budget's quick choices, in dollars a day; anything else is «Other…». */
export const BUDGETS = [1, 5, 20];

/** A budget typed by the person («2», «2,5», «2.50 $»), 0 to 500 dollars. */
export function parseBudget(text: string): number | undefined {
  const amount = text.trim().replace(/^\$\s*|\s*\$$/, "");
  if (!/^(?:\d+(?:[.,]\d*)?|[.,]\d+)$/.test(amount)) return undefined;
  const v = Number(amount.replace(",", "."));
  return v <= 500 ? v : undefined;
}

/** The ChatGPT account's line (chatgptRowText). */
export function accountText(a: ChatGPTAccount | undefined, cloudOn: boolean, lang: Lang): string {
  const t = (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
  if (!a) return t(msg("Not available with this model engine."));
  const who = a.email ? t(msg(" as {email}"), { email: a.email }) : "";
  switch (a.state) {
    case "connecting":
      return t(msg("Sign in to ChatGPT in the browser that opened, then come back here."));
    case "connected":
      if (a.limitReached) return t(msg("Usage limit reached{who}: check it in ChatGPT › Settings › Usage."), { who });
      return t(msg("Connected{who}. Chats can use your plan: it counts toward the plan’s limit, not the dollar budget."), { who }) + (cloudOn ? "" : t(msg(" Turn on “Use cloud models” to choose them in the chat.")));
    case "plan_disabled":
      return t(msg("Connected{who}, but without permission to use the plan: chats cannot use it. Reconnect and allow “Use your ChatGPT plan”."), { who });
    case "needs_sign_in":
      return t(msg("The access{who} expired or was revoked: reconnect the account."), { who });
    default: {
      const base = t(msg("Use your ChatGPT Plus or Pro subscription in chats, without an API key."));
      return a.error ? t(msg("{base} Last attempt: {error}."), { base, error: a.error }) : base;
    }
  }
}

/** The account line is a problem to fix. */
export const accountProblem = (a?: ChatGPTAccount) => a?.state === "needs_sign_in" || a?.state === "plan_disabled" || (a?.state === "disconnected" && !!a.error) || !!a?.limitReached;

/** The sign-in button (hidden while fully connected). */
export function accountButton(a?: ChatGPTAccount) {
  switch (a?.state) {
    case "connected":
    case "plan_disabled":
    case "needs_sign_in":
      return msg("Reconnect");
    case "connecting":
      return msg("Try again");
    default:
      return msg("Continue with ChatGPT");
  }
}

/** «2.00 $ / 10.00 $ per million tokens; ×2 from 200,000 prompt tokens», or why it will not be used. */
export function priceText(p: CloudPrice, lang: Lang) {
  if (p.input === undefined || p.output === undefined) return translate(lang, msg("price missing: it will not be used"));
  const base = translate(lang, msg("{input} / {output} per million tokens"), { input: dollars(p.input, lang), output: dollars(p.output, lang) });
  if (p.longFrom === undefined || p.longFactor === undefined) return base;
  const factor = new Intl.NumberFormat(lang, { maximumFractionDigits: 1 }).format(p.longFactor);
  return translate(lang, msg("{base}; ×{factor} from {from} prompt tokens"), { base, factor, from: new Intl.NumberFormat(lang).format(p.longFrom) });
}

/** The line under a provider's card when closed (ProvidersPage.refresh). */
export function providerLine(p: CloudProvider | undefined, id: ProviderId, cloudOn: boolean, lang: Lang) {
  const t = (text: string) => translate(lang, text);
  let line: string;
  if (!ready(p)) line = id === "custom" ? t(msg("LM Studio, a proxy… · not set up")) : t(msg("No key"));
  else if (!cloudOn) line = `${t(msg("Use cloud models"))} · ${t(msg("Off"))}`;
  else if (!p!.models.length) line = t(msg("No models selected"));
  else line = p!.models.map((m) => m.label).join(" · ") + (p!.enabled ? "" : t(msg(" · off")));
  return id === "custom" && ready(p) ? `${p!.baseUrl} · ${line}` : line;
}

/** One model a provider offers for the saved key (`POST /earendel/cloud/connect`), priced from Earendel's table. */
export type CloudOffer = { id: string; label: string; about: string; input: number; output: number; priceKnown: boolean; suggested: boolean; chosen: boolean };

/** A model id as providers write them (the engine checks again). */
export const modelIdValid = (id: string) => id.length >= 1 && id.length <= 80 && /^[A-Za-z0-9.\-_:]+$/.test(id);

/**
 * The offers; the first time (nothing chosen before) the provider's suggested ones are chosen, and the
 * page saves them at once, as today. Undefined when the answer has no list.
 */
export function parseOffers(v: unknown): { offers: CloudOffer[]; first: boolean } | undefined {
  const o = obj(v);
  if (!Array.isArray(o.models)) return undefined;
  const offers = o.models.flatMap((m) => {
    const x = obj(m);
    const [id, input, output] = [str(x.id), num(x.input_per_mtok), num(x.output_per_mtok)];
    if (!id || !modelIdValid(id) || input === undefined || output === undefined) return [];
    return [{ id, label: (str(x.label) || id).slice(0, 80), about: (str(x.about) ?? "").slice(0, 200), input, output, priceKnown: bool(x.price_known) ?? false, suggested: bool(x.default) ?? false, chosen: bool(x.chosen) ?? false }];
  });
  const first = !offers.some((x) => x.chosen);
  return { offers: first ? offers.map((x) => ({ ...x, chosen: x.suggested })) : offers, first };
}

/** «Fast and capable. 4.00 $ / 20.00 $ per million tokens (input / output). Recommended by the provider.» */
export function offerLine(o: CloudOffer, lang: Lang) {
  const t = (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
  const price = t(msg("{input} / {output} per million tokens (input / output)"), { input: dollars(o.input, lang), output: dollars(o.output, lang) }) + (o.priceKnown ? "" : t(msg(", cautious price")));
  return [catalogText(o.about, lang), price, o.suggested ? t(msg("Recommended by the provider")) : ""]
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => (s.endsWith(".") ? s : `${s}.`))
    .join(" ");
}

/** The models to save after a choice: only id and name; the engine prices them from its table. */
export const chosenModels = (offers: CloudOffer[]) => offers.filter((o) => o.chosen).map((o) => ({ id: o.id, label: o.label }));

/** The address of one's own endpoint: https, or plain http only on this Mac. */
export function addressValid(url: string): boolean {
  if (/[\s@?#\\]/.test(url) || !/^https?:\/\/[^/]/.test(url)) return false;
  try {
    const parsed = new URL(url);
    // Check the literal host too. URL normalises alternate forms like 127.1 which the engine rejects.
    return parsed.protocol === "https:" || loopbackAddress(url);
  } catch {
    return false;
  }
}

/** Only the configured first hop is known. A local service can forward requests. */
export const loopbackAddress = (url: string) => /^https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?(?:\/|$)/.test(url);

/** Where a key is created, per provider (today's cloudKeyPages). */
export const KEY_PAGES: Partial<Record<ProviderId, string>> = {
  anthropic: "https://platform.claude.com/settings/keys",
  openai: "https://platform.openai.com/settings/organization/api-keys",
  xai: "https://console.x.ai/team/default/api-keys",
};

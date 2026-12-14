import { useStore } from "@/state/store";
import { it as italian } from "./it";

export type Lang = "en" | "it";

/** The UI's language: the host's setting (§3.8), English first. */
export const useLang = (): Lang => (useStore((s) => s.settings?.language) === "it" ? "it" : "en");

/** The same, read once outside a component (a toast from a store action). */
export const appLang = (): Lang => (useStore.getState().settings?.language === "it" ? "it" : "en");

/**
 * English text is the key; `{name}` placeholders are filled from `vars`. A key may end in `|context` where one
 * English word needs two Italian ones («All|artifacts» is «Tutti», the chats' «All» «Tutte»); English drops it.
 */
export function translate(lang: Lang, text: string, vars?: Record<string, string | number>): string {
  const english = text.replace(/\|[a-z]+$/, "");
  let out = lang === "it" ? (italian[text] ?? english) : english;
  if (vars) for (const [k, v] of Object.entries(vars)) out = out.replaceAll(`{${k}}`, String(v));
  return out;
}

/** Marks English text kept in data (a table, a rule's answer) that `t()` translates where it is shown. */
export const msg = (text: string) => text;

export function useT() {
  const lang = useLang();
  return (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
}

/** Counted forms: `plural(lang, n, "1 file", "{n} files")`. */
export function plural(lang: Lang, n: number, one: string, many: string) {
  return translate(lang, n === 1 ? one : many, { n });
}

/** Reasoning levels the engine names by id: words in the person's language; any other keeps the host's name. */
export const LEVEL_NAMES: Record<string, string> = {
  none: "Off",
  off: "Off",
  spento: "Off",
  on: "On",
  acceso: "On",
  auto: "Automatic",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "Extra high",
  max: "Max",
};
/** Where a level's Italian is not the word's everyday one: thinking «On» is «Acceso», as 0.5 said (6c, 4.14). */
const LEVEL_IT: Record<string, string> = { on: "Acceso", acceso: "Acceso", auto: "Automatico" };

/** What a level does, under it in the composer's menu as 0.5 says it (6c, 050-4.14). */
export const LEVEL_HINT: Record<string, string> = {
  off: "Does not reason",
  none: "Does not reason",
  minimal: "Reasons very briefly",
  low: "Reasons briefly",
  medium: "Reasons at moderate length",
  high: "Reasons at length",
  acceso: "Reasons",
};

export function levelName(lang: Lang, level: { id: string; name: string }) {
  const en = LEVEL_NAMES[level.id];
  if (!en) return level.name;
  return (lang === "it" && LEVEL_IT[level.id]) || translate(lang, en);
}

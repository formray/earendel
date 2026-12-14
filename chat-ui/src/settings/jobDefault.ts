import { translate, type Lang } from "@/i18n/i18n";
import { obj, str } from "./host";

// What a job does on each model when the person chooses nothing: the engine's own row (`GET /earendel/reasoning`, earendel_core
// thinking::describe), never a fixed string. Founder decision 2026-12-05: Inkling 2 Mini and Qwen3.8 work at
// «medium»; Gemma 4 stays off; the others follow their template (job_default "auto").

/** A job default other than "auto", with the model's own names for it. */
export type JobDefault = { id: string; en: string; it: string };

/** By caller name, the models whose job default the engine sets; the others (and an older engine) are absent. */
export function parseJobDefaults(v: unknown, field: "job_default" | "chat_default" = "job_default"): Record<string, JobDefault> {
  const models = obj(obj(v).models);
  const out: Record<string, JobDefault> = {};
  for (const [id, raw] of Object.entries(models)) {
    const row = obj(raw);
    const level = str(row[field]);
    if (!level || level === "auto") continue;
    const named = (Array.isArray(row.levels) ? row.levels : []).map(obj).find((l) => l.id === level);
    out[id] = { id: level, en: str(named?.en) ?? level, it: str(named?.it) ?? level };
  }
  return out;
}

/** The level a chat holds with nothing chosen, where the engine sets one (0.5.0: Inkling 2 Mini and Qwen3.8 at
 *  «medium», Qwen4 at «high», because their templates write the level at the top of the prompt). */
export const parseChatDefaults = (v: unknown) => parseJobDefaults(v, "chat_default");

/** Off and on are Automatic's own (the native app's «Automatico (predefinito: spento)»); a level is named. */
const SWITCH = ["spento", "acceso"];

/** «Medium (recommended)» for a level (Giuseppe, 2026-12-05, as 0.5.0's 55cf7e7f2); «Automatic (default: off)» for
 *  off or on; plain «Automatic (default)» when the engine sets none. */
export function autoLabel(lang: Lang, d?: JobDefault): string {
  if (!d) return translate(lang, "Automatic (default)");
  const name = lang === "it" ? d.it : d.en;
  if (SWITCH.includes(d.id)) return translate(lang, "Automatic (default: {level})", { level: name.toLowerCase() });
  return translate(lang, "{level} (recommended)", { level: name });
}

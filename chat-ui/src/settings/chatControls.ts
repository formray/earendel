import type { Settings } from "@/contract";
import { msg } from "@/i18n/i18n";

// The person's defaults for how a model answers (today's Open WebUI Settings › General: System Prompt and
// Advanced Parameters), and the same editor for one chat's own values. Labels, start values and ranges are Open
// WebUI v0.11.4's (AdvancedParams.svelte); only the parameters that reach the engine are here.

/**
 * The host's `ChatParams` (S2's 1.31.0): `params` on `/settings` (the person's defaults) and on a conversation
 * (the chat's own); the system prompt is its own field, `system_prompt`, on both. A chat's key wins over the
 * person's, key by key; a key left out is the engine's default. Mirrored here until the generated contract
 * carries it.
 */
export type ChatParams = {
  temperature?: number;
  top_p?: number;
  top_k?: number;
  min_p?: number;
  typical_p?: number;
  repeat_penalty?: number;
  repeat_last_n?: number;
  presence_penalty?: number;
  frequency_penalty?: number;
  seed?: number;
  stop?: string[];
  mirostat?: number;
  mirostat_tau?: number;
  mirostat_eta?: number;
  /** Today's max_tokens; 0 or less is the model's own maximum. */
  num_predict?: number;
};

export type NumberKey = Exclude<keyof ChatParams, "stop">;

/** A number parameter: its slider's range and step, and the value «Custom» starts from. */
export type NumberParam = { kind: "number"; key: NumberKey; label: string; detail: string; start: number; min: number; max: number; step: number; integer?: boolean; slider?: boolean };
export type StopParam = { kind: "stop"; key: "stop"; label: string; detail: string };
export type Param = NumberParam | StopParam;

/** In today's order. Labels in msg() are translated; the others are the engine's own names, as today. */
export const PARAMS: Param[] = [
  { kind: "number", key: "seed", label: msg("Seed"), detail: msg("Sets the random number seed to use for generation. Setting this to a specific number will make the model generate the same text for the same prompt."), start: 0, min: 0, max: Number.MAX_SAFE_INTEGER, step: 1, integer: true, slider: false },
  { kind: "stop", key: "stop", label: msg("Stop Sequence"), detail: msg("Sets the stop sequences to use. When this pattern is encountered, the LLM will stop generating text and return. Multiple stop patterns may be set by specifying multiple separate stop parameters in a modelfile.") },
  { kind: "number", key: "temperature", label: msg("Temperature"), detail: msg("The temperature of the model. Increasing the temperature will make the model answer more creatively."), start: 0.8, min: 0, max: 2, step: 0.05 },
  { kind: "number", key: "num_predict", label: "max_tokens", detail: msg("This option sets the maximum number of tokens the model can generate in its response. Increasing this limit allows the model to provide longer answers, but it may also increase the likelihood of unhelpful or irrelevant content being generated."), start: 128, min: -2, max: 131072, step: 1, integer: true },
  { kind: "number", key: "top_k", label: "top_k", detail: msg("Reduces the probability of generating nonsense. A higher value (e.g. 100) will give more diverse answers, while a lower value (e.g. 10) will be more conservative."), start: 40, min: 0, max: 1000, step: 1, integer: true },
  { kind: "number", key: "top_p", label: "top_p", detail: msg("Works together with top-k. A higher value (e.g., 0.95) will lead to more diverse text, while a lower value (e.g., 0.5) will generate more focused and conservative text."), start: 0.9, min: 0, max: 1, step: 0.05 },
  { kind: "number", key: "min_p", label: "min_p", detail: msg("Alternative to the top_p, and aims to ensure a balance of quality and variety. The parameter p represents the minimum probability for a token to be considered, relative to the probability of the most likely token. For example, with p=0.05 and the most likely token having a probability of 0.9, logits with a value less than 0.045 are filtered out."), start: 0, min: 0, max: 1, step: 0.05 },
  { kind: "number", key: "frequency_penalty", label: "frequency_penalty", detail: msg("Sets a scaling bias against tokens to penalize repetitions, based on how many times they have appeared. A higher value (e.g., 1.5) will penalize repetitions more strongly, while a lower value (e.g., 0.9) will be more lenient. At 0, it is disabled."), start: 1.1, min: -2, max: 2, step: 0.05 },
  { kind: "number", key: "presence_penalty", label: "presence_penalty", detail: msg("Sets a flat bias against tokens that have appeared at least once. A higher value (e.g., 1.5) will penalize repetitions more strongly, while a lower value (e.g., 0.9) will be more lenient. At 0, it is disabled."), start: 0, min: -2, max: 2, step: 0.05 },
  { kind: "number", key: "mirostat", label: "mirostat", detail: msg("Enable Mirostat sampling for controlling perplexity."), start: 0, min: 0, max: 2, step: 1, integer: true },
  { kind: "number", key: "mirostat_eta", label: "mirostat_eta", detail: msg("Influences how quickly the algorithm responds to feedback from the generated text. A lower learning rate will result in slower adjustments, while a higher learning rate will make the algorithm more responsive."), start: 0.1, min: 0, max: 1, step: 0.05 },
  { kind: "number", key: "mirostat_tau", label: "mirostat_tau", detail: msg("Controls the balance between coherence and diversity of the output. A lower value will result in more focused and coherent text."), start: 5, min: 0, max: 10, step: 0.5 },
  { kind: "number", key: "repeat_last_n", label: "repeat_last_n", detail: msg("Sets how far back for the model to look back to prevent repetition."), start: 64, min: -1, max: 128, step: 1, integer: true },
  { kind: "number", key: "repeat_penalty", label: "repeat_penalty", detail: msg("Control the repetition of token sequences in the generated text. A higher value (e.g., 1.5) will penalize repetitions more strongly, while a lower value (e.g., 1.1) will be more lenient. At 1, it is disabled."), start: 1.1, min: -2, max: 2, step: 0.05 },
];

/** Every key the host accepts (it refuses any other). typical_p is not on today's page, but kept when set. */
export const PARAM_KEYS: (keyof ChatParams)[] = [...PARAMS.map((p) => p.key), "typical_p"];

/**
 * A typed number as the host takes it: integers whole, the others to the slider's precision (no
 * 0.15000000000000002), within the slider's range when the field is typed past it. `null` for no number.
 */
export function normalize(p: NumberParam, raw: number): number | null {
  if (!Number.isFinite(raw)) return null;
  const v = Math.min(p.max, Math.max(p.min, raw));
  if (p.integer) return Math.round(v);
  const places = (String(p.step).split(".")[1] ?? "").length + 1;
  return Number(v.toFixed(places));
}

/** Today's text field for the stop sequences: commas between them, nothing trimmed, empty pieces dropped. */
export const stopText = (stop: string[] | undefined) => (stop ?? []).join(",");
export const stopList = (text: string) => text.split(",").filter((s) => s);

/** Only the keys the host knows, and none left empty: «Default» is a key left out. */
export function clean(c: ChatParams): ChatParams {
  const out: ChatParams = {};
  for (const k of PARAM_KEYS) {
    const v = c[k];
    if (v !== undefined && v !== null) (out as Record<string, unknown>)[k] = v;
  }
  return out;
}

/** The person's defaults from GET /settings; `undefined` on a host without them (before 1.31.0). */
export function personDefaults(s: Settings | undefined): { system: string; params: ChatParams } | undefined {
  if (!s || !("params" in s)) return undefined;
  const v = s as Settings & { system_prompt?: string | null; params?: ChatParams | null };
  return { system: v.system_prompt ?? "", params: v.params ?? {} };
}

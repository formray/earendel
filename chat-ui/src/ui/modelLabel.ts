import { displayModel } from "@/modelSlots";
import type { ModelChoice, ReasoningLevel } from "@/contract";

/** Slot names: the same words in every language (they name the slots, ROADMAP «Founder decisions»). */
export const SLOT: Record<string, string> = { light: "Light", medium: "Medium", heavy: "Heavy" };

/**
 * A model as protocol 1.25.0 lists it: `name` the model an Arc level holds now («Inkling 2 Mini»), `label` the
 * level's words («Arc Heavy») and `quant` its file's quantization («Q8_0»); an older host sends neither.
 */
export type NamedModel = ModelChoice;

/** «Q8» for the engine's «Q8_0», as today's menu (loader.js `short`, 2026-11-29); any other quant as it is. */
export const shortQuant = (quant: string | null | undefined) => String(quant ?? "").replace(/^(Q\d+)_0$/i, "$1");

/** The level and the model, the two lines of a row in today's menu: «Arc Heavy» over «Inkling 2 Mini · Q8». */
export function modelParts(m: NamedModel): { level: string | null; model: string } {
  const q = shortQuant(m.quant);
  const level = (m.label && displayModel(m.label)) || (m.slot && SLOT[m.slot] ? `Arc ${SLOT[m.slot]}` : null);
  // With the engine down the host names a level by its own words (name «Arc Light», no label): said once.
  const same = (a: string, b: string) => a.replace(/\s+/g, " ").trim().toLowerCase() === b.replace(/\s+/g, " ").trim().toLowerCase();
  const name = displayModel(m.name);
  return { level: level && !same(level, name) ? level : null, model: name + (q ? ` · ${q}` : "") };
}

/**
 * A model in one line, as today's selector and the line under an answer: «Arc Heavy · Inkling 2 Mini Q8», the
 * level and the model that serves it, never the caller's id (founder, 2026-11-29). While the engine names no
 * model for a level, the level's words alone («Arc Heavy»).
 */
export function modelName(m: NamedModel): string {
  const { level } = modelParts(m);
  const model = modelShort(m);
  return level ? `${level} · ${model}` : model;
}

/** A model in the composer's button, where the row is narrow: the model's own name and quant («Qwen4 35B Q8»), the
 * slot's words left to the button's accessible name and tooltip (coordinator on rc.3, 4.14). */
export function modelShort(m: NamedModel): string {
  const q = shortQuant(m.quant);
  return displayModel(m.name) + (q ? ` ${q}` : "");
}

/** The model an answer names. A model the list does not carry (removed since, or a cloud one) shows as it was stored. */
export function answerModel(id: string, models: ModelChoice[] | undefined): string {
  const m = models?.find((x) => x.id === id);
  return m ? modelName(m) : displayModel(id);
}

const OFF = "spento";
const ON = "acceso";
const isOff = (id: string) => [OFF, "off", "none", "false"].includes(id);

/** A saved local level can outlive the model in a slot. The engine lists efforts lowest first.
 * When reasoning is mandatory, its first effort is the closest available level to Off. */
export function availableLevel(id: string | null | undefined, levels: ReasoningLevel[]): string | null {
  if (!id) return null;
  if (levels.some((level) => level.id === id)) return id;
  if (!isOff(id)) return null;
  const off = levels.find((level) => isOff(level.id));
  if (off) return off.id;
  const first = levels[0]?.id;
  return first && first !== ON && first !== "on" ? first : null;
}

/**
 * The chat's reasoning level carried to the model chosen next, by the host's rule (`thinking::nearest`,
 * contract 1.25.0 §3.8): the levels are each model's own. The same id when the new model has it; off stays off
 * where possible and goes to the minimum otherwise; other efforts keep their position on the scale
 * (Qwen3.8 27B `xhigh` → Inkling 2 Mini `max`, `low` → a switch-only model's `acceso`); else automatic (null).
 */
export function nearestLevel(id: string | null, from: ReasoningLevel[], to: ReasoningLevel[]): string | null {
  if (id == null) return null;
  const target = to.map((l) => l.id);
  if (target.includes(id)) return id;
  if (isOff(id)) return availableLevel(id, to);
  // On, carried to a model with named efforts: it decides per message.
  if (id === ON) return null;
  const thinking = target.filter((x) => x !== OFF);
  const mine = from.map((l) => l.id).filter((x) => x !== OFF);
  const at = mine.indexOf(id);
  if (at < 0) return thinking.some((x) => x !== ON) ? null : (thinking[0] ?? null);
  const share = mine.length <= 1 ? 1 : at / (mine.length - 1);
  return thinking[Math.round(share * Math.max(0, thinking.length - 1))] ?? null;
}

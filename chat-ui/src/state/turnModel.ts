import type { ModelChoice, ModelList } from "@/contract";
import { availableLevel } from "@/ui/modelLabel";
import { useStore } from "./store";

/**
 * The model a turn answers with, as the composer names it and sends it (contract 1.15.4: the send's `model`,
 * else the conversation's, else Arc's default, with no fallback for a model the engine lacks; 1.15.5: an id
 * `GET /models` does not list is refused with 400 «unknown model»).
 *
 * - The chat's choice, when the Mac has it.
 * - A `cloud/…` choice the list does not carry yet (v1 lists no cloud model): named as it is, never replaced by
 *   a local model; the composer says it cannot answer instead of sending (the host refuses it, 1.15.5).
 * - Any other id the list does not carry: sent as it is, the host decides (host-workspace 37ebd573c): a Workspace
 *   model listed only while Open WebUI's server answers runs on its base, a switched-off one or one on a base the
 *   Mac lacks fails saying why, and a name nobody has (an import's old one) answers with the default, which the
 *   answer names.
 * - A listed model the Mac does not have (not downloaded): the default, sent by name, as today's app answers such
 *   a chat (N7.10, heavy-discovery.js).
 * - Before the list has loaded: the choice as it is.
 */
export type TurnModel =
  | { kind: "chosen"; model: ModelChoice }
  | { kind: "cloud"; id: string }
  | { kind: "unlisted"; id: string }
  | { kind: "default"; model: ModelChoice | null };

export function turnModel(list: ModelList | null | undefined, chosen: string | null): TurnModel | null {
  if (!list) return null;
  const pick = list.models.find((m) => m.id === chosen);
  if (pick?.available) return { kind: "chosen", model: pick };
  if (chosen?.startsWith("cloud/") && !pick) return { kind: "cloud", id: chosen };
  if (chosen && !pick) return { kind: "unlisted", id: chosen };
  return { kind: "default", model: list.models.find((m) => m.id === list.default) ?? null };
}

/**
 * The `model` of a send: none when nothing is chosen (Arc's default, the host's to pick), else what
 * [`turnModel`] names, or the choice as it is while the list is unknown.
 */
export function sentModel(use: TurnModel | null, chosen: string | null): string | null {
  if (!chosen || !use) return chosen;
  if (use.kind === "chosen") return use.model.id;
  if (use.kind === "cloud" || use.kind === "unlisted") return use.id;
  return use.model?.id ?? null;
}

/** The `model` of a turn in the shown chat (send, edit, regenerate, continue), by the same rule as the composer. */
export const chatTurnModel = (chosen: string | null | undefined): string | null =>
  sentModel(turnModel(useStore.getState().models, chosen ?? null), chosen ?? null);

/**
 * The reasoning level a turn is sent with: the one chosen, or Auto (null) when the model that answers has
 * levels and that one is missing. A local model with mandatory reasoning takes its minimum for Off.
 */
export function sentReasoning(use: TurnModel | null, chosen: string | null): string | null {
  const model = use && (use.kind === "chosen" || use.kind === "default") ? use.model : null;
  if (chosen == null || !model?.reasoning.length) return chosen;
  if (model.cloud) return model.reasoning.some((l) => l.id === chosen) ? chosen : null;
  return availableLevel(chosen, model.reasoning);
}

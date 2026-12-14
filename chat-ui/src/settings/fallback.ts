import { obj, str } from "./host";

// Models › Fallback (SettingsArcPages.swift `reservePage`): the model on the Mac that answers when a cloud
// request fails. The cloud configuration owns the choice (`fallback_model` in `GET /earendel/cloud`, written
// with `POST /earendel/cloud/config`); the engine names the models it resolved (`GET /earendel/reasoning`).

/** The three slots by their caller names (AGENTS.md: the names stay, the models behind them change). */
export const FALLBACK_SLOTS = [
  { id: "qwen3.5:9b", slot: "Arc Light" },
  { id: "qwen3.8:27b", slot: "Arc Medium" },
  { id: "qwen3.6:35b-coding", slot: "Arc Heavy" },
] as const;

/** The chosen fallback, when it is one of the slots (`config.fallback_model`, or at the top in older engines). */
export function parseFallback(v: unknown): string | undefined {
  const o = obj(v);
  const chosen = str(obj(o.config).fallback_model) ?? str(o.fallback_model);
  return FALLBACK_SLOTS.some((s) => s.id === chosen) ? chosen : undefined;
}

/** The models the engine resolved, by caller name, with the title it gives each. */
export function parseNamed(v: unknown): Record<string, string> {
  const models = obj(obj(v).models);
  return Object.fromEntries(Object.keys(models).map((id) => [id, str(obj(models[id]).title) ?? ""]));
}

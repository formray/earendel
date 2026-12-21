import { FALLBACK_SLOTS } from "@/modelSlots";
import { obj, str } from "./host";

export { FALLBACK_SLOTS };

// Models › Fallback (SettingsArcPages.swift `reservePage`): the model on the Mac that answers when a cloud
// request fails. The cloud configuration owns the choice (`fallback_model` in `GET /earendel/cloud`, written
// with `POST /earendel/cloud/config`); the engine names the models it resolved (`GET /earendel/reasoning`).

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

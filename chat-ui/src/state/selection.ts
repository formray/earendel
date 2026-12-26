import type { ModelChoice, ModelDefaults } from "@/contract";
import { NO_SELECTION, type Selection } from "./drafts";

/**
 * What a model change does to the composer, as today's setDefaults (Chat.svelte 1008-1100) and host-workspace's
 * `defaults` on a `GET /models` entry (37ebd573c, 1.37.0): `tools` named (even empty) are the tools, else they stay
 * (today falls back to the person's own default tools, which 0.6.0's settings do not have, then to the current
 * ones); `skills` always replace them (only skills that are on, none for a model that names none); `filters` named
 * replace them, else they stay; `web_search` supplies the default until the person sets the toggle. Ids come once each, in order.
 * A model with no `defaults` (Arc's own, Auto) selects no skills and leaves the rest, as today.
 */
const ids = (v: unknown) => [...new Set(Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [])];

export function onModelChange(models: ModelChoice[] | undefined, id: string | null, now: Selection = NO_SELECTION): { selection: Selection; web?: boolean } {
  const d: Partial<ModelDefaults> = models?.find((m) => m.id === id)?.defaults ?? {};
  const selection = {
    tools: d.tools == null ? now.tools : ids(d.tools),
    skills: ids(d.skills),
    filters: d.filters == null ? now.filters : ids(d.filters),
  };
  return typeof d.web_search === "boolean" ? { selection, web: d.web_search } : { selection };
}

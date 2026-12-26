/** Saved conversations have protocol ids. Blank chats use a separate key per project, including
 * worktree lanes. The unassigned draft keeps its existing empty key across upgrades. */
export function draftKey(id: string | null, project: string | null): string | null {
  return id ?? (project ? `@draft:${project}` : null);
}

/** Unsent text per conversation, kept in this browser only (inventory 2.15). "" = the new chat. */
const KEY = "earendel.drafts";

function all(): Record<string, string> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, string>;
  } catch {
    return {};
  }
}

export function draftOf(id: string | null): string {
  return all()[id ?? ""] ?? "";
}

export function saveDraft(id: string | null, text: string) {
  const d = all();
  if (text) d[id ?? ""] = text;
  else delete d[id ?? ""];
  localStorage.setItem(KEY, JSON.stringify(d));
}

/** What a draft carries besides its text: files already uploaded and the chats or project files it refers to. */
export type DraftFile = { id: string; name: string; size: number };
export type DraftRef =
  | { conversation_id: string; title: string }
  | { path: string; title: string }
  /** Knowledge picked with «#» (1.40.0), as the import names Open WebUI's items. */
  | { kind: string; id: string; name: string; title: string };
/** A skill named with «$»: its Open WebUI id and the name its chip shows. */
export type DraftSkill = { id: string; name: string };
/**
 * Today's composer selections (Chat.svelte selectedToolIds, selectedSkillIds, selectedFilterIds): Open WebUI ids,
 * the composer's and not the chat's. A model change fills them from the model's defaults (state/selection.ts).
 */
export type Selection = { tools: string[]; skills: string[]; filters: string[] };
export const NO_SELECTION: Selection = { tools: [], skills: [], filters: [] };
/**
 * What a draft carries besides its text: files, references, «$» skills, the selections (kept only when one was
 * made, so a chat without one takes its model's defaults on load, as today's setDefaults) and the web search
 * toggle. Explicit choices survive model changes even when they match the global default.
 */
export type Chips = {
  files: DraftFile[]; refs: DraftRef[]; skills?: DraftSkill[]; selection?: Selection; web?: boolean; webManual?: boolean;
  /** An unsent new chat only. A slot's id can outlive the local model it holds. */
  localModel?: { id: string; name: string; quant: string | null; reasoning: string | null };
};

/** Older drafts only saved overrides. Treat those as deliberate choices. */
export function webChoice(chips: Chips, fallback: boolean) {
  return { web: chips.web ?? fallback, webManual: chips.webManual ?? (chips.web !== undefined) };
}

const CHIPS = "earendel.draftChips";

function allChips(): Record<string, Chips> {
  try {
    return JSON.parse(localStorage.getItem(CHIPS) ?? "{}") as Record<string, Chips>;
  } catch {
    return {};
  }
}

export function chipsOf(id: string | null): Chips {
  const c = allChips()[id ?? ""];
  return {
    files: c?.files ?? [],
    refs: c?.refs ?? [],
    ...(c?.skills?.length ? { skills: c.skills } : {}),
    ...(c?.selection ? { selection: c.selection } : {}),
    ...(typeof c?.web === "boolean" ? { web: c.web } : {}),
    ...(typeof c?.webManual === "boolean" ? { webManual: c.webManual } : {}),
    ...(c?.localModel ? { localModel: c.localModel } : {}),
  };
}

export function saveChips(id: string | null, chips: Chips) {
  const d = allChips();
  const kept: Chips = {
    files: chips.files,
    refs: chips.refs,
    ...(chips.skills?.length ? { skills: chips.skills } : {}),
    ...(chips.selection ? { selection: chips.selection } : {}),
    ...(typeof chips.web === "boolean" ? { web: chips.web } : {}),
    ...(typeof chips.webManual === "boolean" ? { webManual: chips.webManual } : {}),
    ...(chips.localModel ? { localModel: chips.localModel } : {}),
  };
  if (Object.keys(kept).length > 2 || kept.files.length || kept.refs.length) d[id ?? ""] = kept;
  else delete d[id ?? ""];
  localStorage.setItem(CHIPS, JSON.stringify(d));
}

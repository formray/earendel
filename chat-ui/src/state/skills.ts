import { create } from "zustand";
import { api } from "./store";
import type { SkillItem, SkillList } from "./commands";

// The Open WebUI skills for «$» and «/», asked of the host for the typed letters 200 ms after the last one, as
// today's list asks (Commands/Skills.svelte: getSkillItems(query), its first page). An answer for letters the
// person has since changed is dropped. No Open WebUI (503 open_webui_unavailable): none.

export const useSkills = create<{ skills: SkillItem[] }>(() => ({ skills: [] }));

let timer: ReturnType<typeof setTimeout> | undefined;
let asked = "";

export function loadSkills(q: string): void {
  clearTimeout(timer);
  asked = q;
  timer = setTimeout(() => {
    api()
      .request<SkillList>("GET", `/skills?q=${encodeURIComponent(q)}`)
      .then(
        (r) => {
          if (Array.isArray(r?.skills)) rememberSkillNames(r.skills);
          if (asked === q) useSkills.setState({ skills: Array.isArray(r?.skills) ? r.skills : [] });
        },
        () => asked === q && useSkills.setState({ skills: [] }),
      );
  }, 200);
}

/** The menu closed (or its letters changed): the lookup not yet sent is not sent. */
export function cancelSkills(): void {
  clearTimeout(timer);
  timer = undefined;
}

/**
 * The skills' names by id, for the labels a sent question keeps (B11): the ones the composer picked or listed, and
 * the host's first page (`GET /skills?q=`), asked once while the app runs. A skill not among them (gone, or past
 * the first page) is shown by its id.
 */
export const useSkillNames = create<{ names: Record<string, string> }>(() => ({ names: {} }));

export function rememberSkillNames(list: { id: string; name: string }[]): void {
  const fresh = list.filter((k) => k.id && k.name && useSkillNames.getState().names[k.id] !== k.name);
  if (fresh.length) useSkillNames.setState((s) => ({ names: { ...s.names, ...Object.fromEntries(fresh.map((k) => [k.id, k.name])) } }));
}

let namesAsked = false;

export function askSkillNames(): void {
  if (namesAsked) return;
  namesAsked = true;
  Promise.resolve()
    .then(() => api().request<SkillList>("GET", "/skills?q="))
    .then(
      (r) => rememberSkillNames(Array.isArray(r?.skills) ? r.skills : []),
      // No Open WebUI now: the ids stay, and the next question that names a skill asks again.
      () => void (namesAsked = false),
    );
}

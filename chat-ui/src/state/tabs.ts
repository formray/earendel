import { useSyncExternalStore } from "react";
import type { Conversation } from "@/contract";
import { setPref, usePrefs } from "@/settings/prefs";
import { navigate } from "./route";

/**
 * Session tabs (today's top bar: tabs, "+", Close Tab, Next/Previous Tab). Each tab shows one chat, or
 * a new chat (null). The address still names the chat on screen.
 */
export type Tabs = { ids: (string | null)[]; active: number };

export function openIn(t: Tabs, id: string | null): Tabs {
  const at = t.ids.indexOf(id);
  if (at >= 0) return { ids: t.ids, active: at };
  const ids = [...t.ids];
  ids[t.active] = id;
  return { ids, active: t.active };
}

export function addTab(t: Tabs): Tabs {
  const ids = [...t.ids];
  ids.splice(t.active + 1, 0, null);
  return { ids, active: t.active + 1 };
}

export function closeTab(t: Tabs, i: number): Tabs {
  const ids = t.ids.filter((_, j) => j !== i);
  if (!ids.length) return { ids: [null], active: 0 };
  const active = i < t.active ? t.active - 1 : i === t.active ? Math.min(i, ids.length - 1) : t.active;
  return { ids, active };
}

export const step = (t: Tabs, by: 1 | -1): Tabs => ({ ids: t.ids, active: (t.active + by + t.ids.length) % t.ids.length });

export function forget(t: Tabs, id: string): Tabs {
  let next = t;
  for (let i = next.ids.indexOf(id); i >= 0; i = next.ids.indexOf(id)) next = closeTab(next, i);
  return next;
}

/**
 * The tabs against the chats the host has (the whole list, archived too): a tab of a chat imported from today's
 * app (its Open WebUI id, carried over in EarendelSessionTabs) shows the chat it became (`imported_from.id`); a
 * tab no chat answers to goes, and so does a second tab of the same chat; new-chat tabs, `keep` (the chat
 * on screen, perhaps not listed yet) and temporary chats (never listed; another window's too, since the tabs are
 * the host's: one whose chat is gone leaves when it is checked or opened, state/temporary.ts) stay. Unchanged, the same object.
 */
export function reconcile(t: Tabs, known: Record<string, Conversation>, keep: string | null, alive: Record<string, unknown> = {}): Tabs {
  const imported = new Map<string, string>();
  for (const c of Object.values(known)) if (c.imported_from?.id) imported.set(c.imported_from.id, c.id);
  const mapped = t.ids.map((id) => (id === null || id === keep || known[id] || alive[id] !== undefined || id.startsWith("temporary:") ? id : (imported.get(id) ?? undefined)));
  let next: Tabs = { ids: mapped.map((id) => id ?? null), active: t.active };
  for (let i = mapped.length - 1; i >= 0; i--) {
    const id = mapped[i];
    if (id === undefined || (id !== null && mapped.indexOf(id) < i)) next = closeTab(next, i);
  }
  const same = next.active === t.active && next.ids.length === t.ids.length && next.ids.every((x, i) => x === t.ids[i]);
  return same ? t : next;
}

/**
 * Kept as today's window keeps them: the page keys `EarendelSessionTabs` (each tab's chat, "" for a new chat)
 * and `EarendelSessionSelected` (prefs.ts), so they follow the host once /preferences carries them.
 */
let cache: { tabs: unknown; selected: unknown; value: Tabs } | null = null;

function current(): Tabs {
  const values = usePrefs.getState().values;
  const tabs = values.EarendelSessionTabs;
  const selected = values.EarendelSessionSelected;
  if (cache && cache.tabs === tabs && cache.selected === selected) return cache.value;
  const kept = Array.isArray(tabs) ? tabs : [];
  const ids = kept.length ? kept.map((x) => x || null) : [null];
  const n = typeof selected === "number" && Number.isFinite(selected) ? Math.round(selected) : 0;
  cache = { tabs, selected, value: { ids, active: Math.min(Math.max(0, n), ids.length - 1) } };
  return cache.value;
}

export function setTabs(next: Tabs) {
  const now = current();
  if (next.active === now.active && next.ids.length === now.ids.length && next.ids.every((x, i) => x === now.ids[i])) return;
  setPref("EarendelSessionTabs", next.ids.map((x) => x ?? ""));
  setPref("EarendelSessionSelected", next.active);
}

export const getTabs = current;

/**
 * Reconciles the tabs as they are now, never a copy taken at the last render: the route's own change of tab
 * (a new chat saved under its id by its first message) is already in them, and stays.
 */
export function reconcileTabs(known: Record<string, Conversation>, keep: string | null, alive: Record<string, unknown> = {}) {
  const now = current();
  const next = reconcile(now, known, keep, alive);
  if (next !== now) setTabs(next);
}

export const useTabs = () => useSyncExternalStore(usePrefs.subscribe, current);

/** Changes the tabs and shows the selected tab's chat. */
export function goTabs(next: Tabs) {
  setTabs(next);
  navigate(next.ids[next.active] ?? null);
}

export const tabCommands = {
  newTab: () => goTabs(addTab(current())),
  closeTab: () => goTabs(closeTab(current(), current().active)),
  nextTab: () => goTabs(step(current(), 1)),
  previousTab: () => goTabs(step(current(), -1)),
  select: (i: number) => goTabs({ ids: current().ids, active: i }),
  close: (i: number) => goTabs(closeTab(current(), i)),
};

import { useEffect, useMemo } from "react";
import { pref, setPref, usePref } from "@/settings/prefs";
import type { Conversation } from "@/contract";

/**
 * How the chat list is grouped, ordered and filtered (N2.1–N2.4), as today's sidebar menu: by day or by
 * project, last activity or title, a state filter, and the archived chats as a last section.
 */
export type ListView = {
  grouping: "date" | "project" | "status";
  order: "recent" | "created" | "title";
  state: "all" | "working" | "unread" | "attention" | "quiet";
  archived: boolean;
};

/** A chat's state as the list shows it: Arc works, waits for the person, finished unseen, or nothing. */
export type ChatState = "working" | "attention" | "unread" | "quiet";

export const DEFAULT_VIEW: ListView = { grouping: "project", order: "recent", state: "all", archived: false };

/**
 * The view is the person's settings, under 0.5's keys (EarendelSessionGrouping…): a 0.5 choice migrated or a
 * settings file imported arranges the list, and an export carries it (the rc.17 walk, 2026-12-09: the page kept
 * it in its own storage only). A choice this page kept there before goes into the settings once.
 */
const OLD_KEY = "earendel.list-view";

function carryOld() {
  let raw: string | null;
  try {
    raw = localStorage.getItem(OLD_KEY);
    if (raw !== null) localStorage.removeItem(OLD_KEY);
  } catch {
    return;
  }
  if (raw === null) return;
  try {
    const v = JSON.parse(raw) as Partial<ListView>;
    if (v.grouping === "project") setPref("EarendelSessionGrouping", "project");
    if (v.order === "title") setPref("EarendelSessionOrder", "title");
    const state = (["working", "unread", "attention", "quiet"] as const).find((s) => s === v.state);
    if (state) setPref("EarendelSessionState", state);
    if (v.archived === true) setPref("EarendelSessionArchived", true);
  } catch {
    // A broken value: nothing to carry.
  }
}

const viewOf = (grouping: string, order: string, state: string, archived: boolean): ListView => ({
  grouping: grouping === "project" || grouping === "status" ? grouping : "date",
  order: order === "title" || order === "created" ? order : "recent",
  state: (["working", "unread", "attention", "quiet"] as const).find((s) => s === state) ?? "all",
  archived,
});

export function getListView(): ListView {
  carryOld();
  return viewOf(pref("EarendelSessionGrouping"), pref("EarendelSessionOrder"), pref("EarendelSessionState"), pref("EarendelSessionArchived"));
}

export function setListView(change: Partial<ListView>) {
  carryOld();
  if (change.grouping) setPref("EarendelSessionGrouping", change.grouping);
  if (change.order) setPref("EarendelSessionOrder", change.order);
  if (change.state) setPref("EarendelSessionState", change.state);
  if (change.archived !== undefined) setPref("EarendelSessionArchived", change.archived);
}

/** Anything besides the defaults narrows or reorders the list: the menu's button says so. */
export const isCustom = (v: ListView) =>
  v.grouping !== DEFAULT_VIEW.grouping || v.order !== DEFAULT_VIEW.order || v.state !== DEFAULT_VIEW.state || v.archived;

export function useListView(): ListView {
  useEffect(carryOld, []);
  const grouping = usePref("EarendelSessionGrouping");
  const order = usePref("EarendelSessionOrder");
  const state = usePref("EarendelSessionState");
  const archived = usePref("EarendelSessionArchived");
  return useMemo(() => viewOf(grouping, order, state, archived), [grouping, order, state, archived]);
}

const admits = (filter: ListView["state"], s: ChatState) => filter === "all" || filter === s;

export type Arranged = {
  pinned: Conversation[];
  /** Groups of the other chats: `day` holds the newest chat's time for a by-day label; `project` the project's id (null: «Chat»). */
  groups: ({ kind: "day"; at: number; items: Conversation[] } | { kind: "project"; project: string | null; items: Conversation[] } | { kind: "state"; state: ChatState; items: Conversation[] })[];
  archived: Conversation[];
};

/** By project: the person's projects shown even with no chat, and their order (`orderProjects`). */
export type ProjectsView = { known?: string[]; order?: (ids: string[], latest: (id: string) => number) => string[] };

/**
 * The list's sections for a view: pinned first, then the rest by day bands (`dayBand` names a time's band) or by
 * project (`projectOf`, the project's id; chats without one first, in «Chat», as Hermes' Home; then projects in
 * `projects.order`, else by latest activity), then the archived ones when asked. The state filter applies to all of them. A chat filed in an
 * old folder is listed like any other: folders are no longer a section (2026-12-10), their data stays.
 */
export function arrange(
  chats: Conversation[],
  view: ListView,
  stateOf: (c: Conversation) => ChatState,
  dayBand: (at: number) => string,
  projectOf: (c: Conversation) => string | null = (c) => c.project?.trim() || null,
  projects: ProjectsView = {},
): Arranged {
  // As Hermes' Ordering: last activity, creation (newest first; `created_at`), or the title A to Z.
  const order = (list: Conversation[]) =>
    [...list].sort(
      view.order === "title"
        ? (a, b) => (a.title || "").localeCompare(b.title || "", undefined, { numeric: true, sensitivity: "base" })
        : view.order === "created"
          ? (a, b) => b.created_at - a.created_at
          : (a, b) => b.updated_at - a.updated_at,
    );
  const shown = chats.filter((c) => admits(view.state, stateOf(c))).sort((a, b) => b.updated_at - a.updated_at);
  const live = shown.filter((c) => !c.archived);
  const pinned = order(live.filter((c) => c.pinned));
  const rest = live.filter((c) => !c.pinned);
  const groups: Arranged["groups"] = [];
  if (view.grouping === "project") {
    const latest = new Map<string, number>();
    for (const c of rest) {
      const p = projectOf(c);
      if (p) latest.set(p, Math.max(latest.get(p) ?? 0, c.updated_at));
    }
    // A project with no chat (an imported folder) shows only when nothing is filtered out.
    if (view.state === "all") for (const p of projects.known ?? []) if (!latest.has(p)) latest.set(p, 0);
    const byActivity = (ids: string[], at: (id: string) => number) => [...ids].sort((a, b) => at(b) - at(a));
    const ids = (projects.order ?? byActivity)([...latest.keys()], (id) => latest.get(id) ?? 0);
    // «Chat» (Hermes' Home) comes first and stays, empty too, when nothing is filtered out: it says how to start a
    // chat with no project.
    const loose = rest.filter((c) => !projectOf(c));
    if (loose.length || view.state === "all") groups.push({ kind: "project", project: null, items: order(loose) });
    for (const p of ids) groups.push({ kind: "project", project: p, items: order(rest.filter((c) => projectOf(c) === p)) });
  } else if (view.grouping === "status") {
    // Hermes' Group › Status, with the Status filter's states, in its order: needs you, working, unread, finished.
    for (const state of ["attention", "working", "unread", "quiet"] as const) {
      const items = rest.filter((c) => stateOf(c) === state);
      if (items.length) groups.push({ kind: "state", state, items: order(items) });
    }
  } else {
    const bands = new Map<string, Conversation[]>();
    for (const c of rest) {
      const band = dayBand(c.updated_at);
      bands.set(band, [...(bands.get(band) ?? []), c]);
    }
    for (const items of bands.values()) groups.push({ kind: "day", at: items[0]!.updated_at, items: order(items) });
  }
  return { pinned, groups, archived: view.archived ? order(shown.filter((c) => c.archived)) : [] };
}

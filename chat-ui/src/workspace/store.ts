import { create } from "zustand";
import { pref, setPref, usePrefs } from "@/settings/prefs";
import { followAppEvents } from "@/state/store";
import { disposeBrowserPage } from "./browser/history";
import { closeSection, panelTabs, showSection, type PanelTabs, type Section } from "./layout/tabs";
import { clamp, PANEL, TERMINAL } from "./layout/widths";

/** What the panel remembers across launches: today's preferences (ChatPanelHost.swift, Workspace.swift), which follow the host. */
type Kept = {
  /** The side panel is shown (`EarendelRightColumn`). */
  open: boolean;
  /** `EarendelPanelTabs` and `EarendelPanelSelected`. */
  tabs: PanelTabs;
  /** `EarendelPanelWidth`. */
  width: number;
  /** The terminals sit in the bottom strip across the window (layout Develop) and it is shown (`EarendelTerminalBottom` and `EarendelTerminalShown`). */
  bottom: boolean;
  /** `EarendelTerminalHeight`. */
  bottomHeight: number;
};

/** The person's view choices around the chat. */
type Workspace = Kept & {
  /** The panel takes the whole width beside the sessions. */
  expanded: boolean;
  /** Sections with an unsaved edit (the Files editor): a dot after the tab's title. */
  unsaved: Section[];
  /** A tab whose close waits for the person's answer about its unsaved edit. */
  closing: Section | null;
  /** Counts the undos and redos done here: each changes the project's folder, not the job, so Changes reads the review again. */
  restores: number;
};

function kept(): Kept {
  return {
    open: pref("EarendelRightColumn"),
    tabs: panelTabs(pref("EarendelPanelTabs"), pref("EarendelPanelSelected")),
    width: clamp(pref("EarendelPanelWidth"), PANEL),
    bottom: pref("EarendelTerminalBottom") && pref("EarendelTerminalShown"),
    bottomHeight: clamp(pref("EarendelTerminalHeight"), TERMINAL),
  };
}

export const useWorkspace = create<Workspace>(() => ({ ...kept(), expanded: false, unsaved: [], closing: null, restores: 0 }));

const set = useWorkspace.setState;
const get = useWorkspace.getState;

const sameTabs = (a: PanelTabs, b: PanelTabs) => a.selected === b.selected && a.open.length === b.open.length && a.open.every((s, i) => s === b.open[i]);

// The preferences are the truth: a change made here, by a layout in Settings or by the host reaches the panel.
// An open panel with no tab shows Files, as today's `selectedPanel` (a layout opens it on a fresh profile).
function follow() {
  const k = kept();
  if (k.open && !k.tabs.selected) return keep({ tabs: showSection(k.tabs, "files") });
  const s = get();
  const tabs = sameTabs(s.tabs, k.tabs) ? s.tabs : k.tabs;
  if (s.open === k.open && s.tabs === tabs && s.width === k.width && s.bottom === k.bottom && s.bottomHeight === k.bottomHeight) return;
  set({ ...k, tabs, expanded: k.open && s.expanded });
}
usePrefs.subscribe(follow);
follow();

/** Writes what changed; the subscription above shows it. A closing panel is written before its tabs and an
 *  opening one after them, so the panel is never open without a tab on the way. Hiding the bottom strip
 *  leaves the terminals' place, as ⌃⌘T today. */
function keep(next: Partial<Kept>) {
  if (next.open === false) setPref("EarendelRightColumn", false);
  if (next.tabs) {
    setPref("EarendelPanelTabs", next.tabs.open);
    setPref("EarendelPanelSelected", next.tabs.selected ?? "");
  }
  if (next.open === true) setPref("EarendelRightColumn", true);
  if (next.width !== undefined) setPref("EarendelPanelWidth", next.width);
  if (next.bottom === true) setPref("EarendelTerminalBottom", true);
  if (next.bottom !== undefined) setPref("EarendelTerminalShown", next.bottom);
  if (next.bottomHeight !== undefined) setPref("EarendelTerminalHeight", next.bottomHeight);
}

/** Opens `section`'s tab. One set of terminals: the Terminal tab takes them from the bottom strip, which closes. */
export function openSection(section: Section) {
  const s = get();
  keep({ tabs: showSection(s.tabs, section), open: true, ...(section === "terminal" && s.bottom && { bottom: false }) });
}

/** A tab's ×: the shown one moves to its neighbour; the panel closes with the last tab. One with an unsaved
 *  edit is only marked `closing` until the person has answered (`asked`). */
export function closeTab(section: Section, { asked = false } = {}) {
  const s = get();
  if (!asked && s.unsaved.includes(section)) return set({ closing: section });
  if (section === "browser" && s.tabs.open.includes("browser")) disposeBrowserPage();
  const tabs = closeSection(s.tabs, section);
  set({ closing: null, expanded: tabs.open.length > 0 && s.expanded });
  keep({ tabs, open: s.open && tabs.open.length > 0 });
}

/** The person kept the tab open (Cancel). */
export function keepTab() {
  set({ closing: null });
}

export function togglePanel() {
  const s = get();
  if (!s.open) return openSection(s.tabs.selected ?? "files");
  set({ expanded: false });
  keep({ open: false });
}

export const toggleExpanded = () => set((s) => ({ expanded: !s.expanded }));

export function setPanelWidth(width: number) {
  set({ expanded: false });
  keep({ width: clamp(width, PANEL) });
}

/** ⌃⌘T: the bottom strip with the terminals, taking them from the panel's Terminal tab (their shells stay). */
export function toggleBottom() {
  const s = get();
  if (s.bottom) return keep({ bottom: false });
  const tabs = closeSection(s.tabs, "terminal");
  keep({ bottom: true, tabs, open: s.open && tabs.open.length > 0 });
}

export const setBottomHeight = (h: number) => keep({ bottomHeight: clamp(h, TERMINAL) });

export function setUnsaved(section: Section, dirty: boolean) {
  set((s) => (s.unsaved.includes(section) === dirty ? s : { unsaved: dirty ? [...s.unsaved, section] : s.unsaved.filter((x) => x !== section) }));
}

const changed = () => set((s) => ({ restores: s.restores + 1 }));

// The app's other windows show the same projects: an undo or redo in one is told to the others,
// which read their reviews again and say nothing back.
const windows = typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel("earendel.workspace");
windows?.addEventListener("message", (e) => e.data === "restored" && changed());

// The host tells every undo and redo, from any client (Swift app, API), on the app stream (1.47.0).
followAppEvents((e) => (e.type === "job.undone" || e.type === "job.redone") && changed());

/** An undo or redo answered: the folder is no longer what the review showed, here and in the app's other windows. */
export function restored() {
  changed();
  windows?.postMessage("restored");
}

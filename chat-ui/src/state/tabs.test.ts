import { afterEach, describe, expect, it } from "vitest";
import { pref, setPref, usePrefs } from "@/settings/prefs";
import type { Conversation } from "@/contract";
import { addTab, closeTab, forget, getTabs, openIn, reconcile, reconcileTabs, setTabs, step, type Tabs } from "./tabs";

const T = (ids: (string | null)[], active = 0): Tabs => ({ ids, active });

describe("session tabs", () => {
  it("opening a chat shows it in the current tab, or switches to the tab that already has it", () => {
    expect(openIn(T(["a", "b"], 0), "c")).toEqual(T(["c", "b"], 0));
    expect(openIn(T(["a", "b"], 0), "b")).toEqual(T(["a", "b"], 1));
    expect(openIn(T([null], 0), "a")).toEqual(T(["a"], 0));
    expect(openIn(T(["a", null], 0), null)).toEqual(T(["a", null], 1));
  });

  it("+ adds a new-chat tab after the current one and selects it", () => {
    expect(addTab(T(["a", "b"], 0))).toEqual(T(["a", null, "b"], 1));
  });

  it("closing a tab selects its right neighbour, else the left; the last tab becomes a new chat", () => {
    expect(closeTab(T(["a", "b", "c"], 1), 1)).toEqual(T(["a", "c"], 1));
    expect(closeTab(T(["a", "b", "c"], 2), 2)).toEqual(T(["a", "b"], 1));
    expect(closeTab(T(["a", "b", "c"], 2), 0)).toEqual(T(["b", "c"], 1));
    expect(closeTab(T(["a"], 0), 0)).toEqual(T([null], 0));
  });

  it("next and previous wrap around", () => {
    expect(step(T(["a", "b", "c"], 2), 1).active).toBe(0);
    expect(step(T(["a", "b", "c"], 0), -1).active).toBe(2);
  });

  it("a deleted chat leaves every tab it was in", () => {
    expect(forget(T(["a", "b", "a"], 2), "a")).toEqual(T(["b"], 0));
    expect(forget(T(["a"], 0), "a")).toEqual(T([null], 0));
  });
});

describe("the tabs are kept as today's window keeps them (EarendelSessionTabs, EarendelSessionSelected)", () => {
  afterEach(() => {
    localStorage.clear();
    usePrefs.getState().load();
  });

  it("each tab's chat, \"\" for a new chat, and the selected one, read back after a reload", () => {
    setTabs({ ids: ["c1", null, "c2"], active: 2 });
    expect(pref("EarendelSessionTabs")).toEqual(["c1", "", "c2"]);
    expect(pref("EarendelSessionSelected")).toBe(2);
    usePrefs.setState({ values: {} });
    usePrefs.getState().load();
    expect(getTabs()).toEqual({ ids: ["c1", null, "c2"], active: 2 });
  });

  it("no tabs kept is one new chat; a selection past the end is the last tab", () => {
    expect(getTabs()).toEqual({ ids: [null], active: 0 });
    setPref("EarendelSessionTabs", ["c1", "c2"]);
    setPref("EarendelSessionSelected", 9);
    expect(getTabs()).toEqual({ ids: ["c1", "c2"], active: 1 });
  });
});

describe("tabs carried over from today's app (EarendelSessionTabs holds Open WebUI's chat ids)", () => {
  const conv = (id: string, old?: string): Conversation => ({ id, title: id, created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, imported_from: old ? { source: "open-webui", id: old, imported_at: 1 } : null });
  const known = Object.fromEntries([conv("n1", "old-1"), conv("n2", "old-2"), conv("n3")].map((c) => [c.id, c]));

  it("a tab of an imported chat shows that chat; a tab no chat answers to goes; new-chat tabs stay", () => {
    expect(reconcile(T(["old-1", null, "gone", "old-2"], 3), known, null)).toEqual(T(["n1", null, "n2"], 2));
  });

  it("known chats and the chat on screen stay; a second tab of the same chat goes", () => {
    expect(reconcile(T(["n3", "old-1", "n1", "fresh"], 1), known, "fresh")).toEqual(T(["n3", "n1", "fresh"], 1));
  });

  it("nothing left is one new chat, and an unchanged list is the same object", () => {
    expect(reconcile(T(["gone", "lost"], 1), known, null)).toEqual(T([null], 0));
    const same = T(["n1", null], 1);
    expect(reconcile(same, known, null)).toBe(same);
  });

  it("a new chat saved under its id by its first message keeps its tab (the tabs as they are now, not as last drawn)", () => {
    setTabs(T(["n1", null], 1));
    setTabs(openIn(getTabs(), "fresh"));
    reconcileTabs(known, "fresh");
    expect(getTabs()).toEqual(T(["n1", "fresh"], 1));
    localStorage.clear();
    usePrefs.getState().load();
  });
});

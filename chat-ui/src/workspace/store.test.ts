import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useBrowser } from "./browser/history";
import { applyLayout } from "@/settings/layout";
import { pref, setPref, usePrefs } from "@/settings/prefs";
import { closeTab, openSection, restored, setBottomHeight, setPanelWidth, toggleBottom, togglePanel, useWorkspace } from "./store";

beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
  useWorkspace.setState({ expanded: false, unsaved: [], closing: null });
});

describe("the panel's state, kept as today's preferences (ChatPanelHost.swift, Workspace.swift)", () => {
  it("starts closed with no tab, the panel 320 wide and the bottom terminal 220 high", () => {
    const s = useWorkspace.getState();
    expect([s.open, s.tabs, s.width, s.bottom, s.bottomHeight]).toEqual([false, { open: [], selected: null }, 320, false, 220]);
  });

  it("writes the open tabs, the shown one and the open panel", () => {
    openSection("files");
    openSection("changes");
    expect([pref("EarendelRightColumn"), pref("EarendelPanelTabs"), pref("EarendelPanelSelected")]).toEqual([true, ["files", "changes"], "changes"]);
    togglePanel();
    expect(pref("EarendelRightColumn")).toBe(false);
  });

  it("writes the width and the height within today's limits", () => {
    setPanelWidth(2000);
    setBottomHeight(50);
    expect([pref("EarendelPanelWidth"), pref("EarendelTerminalHeight")]).toEqual([760, 120]);
    expect([useWorkspace.getState().width, useWorkspace.getState().bottomHeight]).toEqual([760, 120]);
  });

  it("⌃⌘T shows the terminals at the bottom, then hides them there (EarendelTerminalShown), as today", () => {
    toggleBottom();
    expect([pref("EarendelTerminalBottom"), pref("EarendelTerminalShown")]).toEqual([true, true]);
    toggleBottom();
    expect([pref("EarendelTerminalBottom"), pref("EarendelTerminalShown")]).toEqual([true, false]);
    expect(useWorkspace.getState().bottom).toBe(false);
  });

  it("follows a change made elsewhere: a layout from Settings, or the host's copy", () => {
    applyLayout("develop");
    expect([useWorkspace.getState().open, useWorkspace.getState().bottom]).toEqual([true, true]);
    setPref("EarendelPanelTabs", ["changes", "nope", "changes"]);
    setPref("EarendelPanelSelected", "changes");
    expect(useWorkspace.getState().tabs).toEqual({ open: ["changes"], selected: "changes" });
    applyLayout("simple");
    expect(useWorkspace.getState().open).toBe(false);
  });

  it("an open panel with no tab shows Files, as today (`selectedPanel`): Develop on a fresh profile", () => {
    applyLayout("develop");
    expect(useWorkspace.getState().tabs).toEqual({ open: ["files"], selected: "files" });
    expect([pref("EarendelPanelTabs"), pref("EarendelPanelSelected")]).toEqual([["files"], "files"]);
    closeTab("files");
    expect([useWorkspace.getState().open, useWorkspace.getState().tabs.open]).toEqual([false, []]);
  });
});

describe("workspace store", () => {
  it("opening the Terminal tab takes the terminals from the bottom strip", () => {
    toggleBottom();
    expect(useWorkspace.getState().bottom).toBe(true);
    openSection("terminal");
    const s = useWorkspace.getState();
    expect(s.bottom).toBe(false);
    expect(s.open).toBe(true);
    expect(s.tabs).toEqual({ open: ["terminal"], selected: "terminal" });
  });

  it("the bottom strip takes them back and the panel closes with its last tab", () => {
    openSection("terminal");
    toggleBottom();
    const s = useWorkspace.getState();
    expect(s.bottom).toBe(true);
    expect(s.tabs.open).toEqual([]);
    expect(s.open).toBe(false);
  });

  it("the bottom strip leaves the other tabs and the panel open", () => {
    openSection("files");
    openSection("terminal");
    toggleBottom();
    const s = useWorkspace.getState();
    expect(s.tabs).toEqual({ open: ["files"], selected: "files" });
    expect(s.open).toBe(true);
    toggleBottom();
    expect(useWorkspace.getState().bottom).toBe(false);
    expect(useWorkspace.getState().tabs.open).toEqual(["files"]);
  });

  it("other sections leave the bottom strip where it is", () => {
    toggleBottom();
    openSection("changes");
    expect(useWorkspace.getState().bottom).toBe(true);
  });

  it("closing the last tab closes the panel; reopening shows Files", () => {
    openSection("changes");
    closeTab("changes");
    expect(useWorkspace.getState().open).toBe(false);
    togglePanel();
    expect(useWorkspace.getState().tabs.selected).toBe("files");
  });

  it("closing Files with an unsaved edit asks first and keeps the tab", () => {
    openSection("files");
    useWorkspace.setState({ unsaved: ["files"] });
    closeTab("files");
    expect(useWorkspace.getState().tabs.open).toEqual(["files"]);
    expect(useWorkspace.getState().closing).toBe("files");
    closeTab("files", { asked: true });
    expect(useWorkspace.getState().tabs.open).toEqual([]);
    expect(useWorkspace.getState().closing).toBeNull();
  });
});

describe("an undo or redo made in another of the app's windows", () => {
  // Another window of the app, as the browser gives it: the same channel, another instance.
  let other: BroadcastChannel;
  let heard: unknown[];
  beforeEach(() => {
    other = new BroadcastChannel("earendel.workspace");
    heard = [];
    other.onmessage = (e) => heard.push(e.data);
  });
  afterEach(() => other.close());
  const settle = () => new Promise((r) => setTimeout(r, 20));

  it("reaches this window: Changes reads the review again", async () => {
    const before = useWorkspace.getState().restores;
    other.postMessage("restored");
    await settle();
    expect(useWorkspace.getState().restores).toBe(before + 1);
    // Heard, not said again: the other windows already know.
    expect(heard).toEqual([]);
  });

  it("made here is told to the other windows once", async () => {
    restored();
    await settle();
    expect(heard).toEqual(["restored"]);
  });
});

describe("the Browser tab owns its page", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    useBrowser.setState({ url: null, back: [], forward: [] });
  });

  it("disposes the native page only on tab close, including when a chat change closes a hidden tab", () => {
    const close = vi.fn(async () => {});
    vi.stubGlobal("earendelShell", { browser: { close } });
    openSection("browser");
    openSection("files");
    closeTab("files");
    togglePanel();
    expect(close).not.toHaveBeenCalled();
    closeTab("browser");
    expect(close).toHaveBeenCalledTimes(1);
    closeTab("browser");
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("clears the fallback frame and both navigation stacks before another chat opens the tab", () => {
    openSection("browser");
    useBrowser.setState({ url: "https://example.org/a", back: ["first"], forward: ["last"] });
    togglePanel();
    expect(useBrowser.getState().url).toBe("https://example.org/a");
    closeTab("browser");
    openSection("browser");
    expect(useBrowser.getState()).toEqual({ url: null, back: [], forward: [] });
  });
});

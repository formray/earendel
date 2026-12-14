import { beforeEach, describe, expect, it, vi } from "vitest";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { exportArchive } from "./archive";
import { pref, PREFS, resetPrefs, setPref, usePrefs } from "./prefs";

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
});

describe("preferences", () => {
  it("gives the default until the person picks, and keeps only what differs", () => {
    expect(pref("EarendelAccent")).toBe("earendel");
    setPref("EarendelAccent", "sage");
    expect(pref("EarendelAccent")).toBe("sage");
    setPref("EarendelAccent", "earendel");
    expect(usePrefs.getState().values).not.toHaveProperty("EarendelAccent");
  });

  it("refuses a value outside the choices and keeps the one before", () => {
    setPref("EarendelInterfaceScale", 125);
    setPref("EarendelInterfaceScale", 133 as never);
    expect(pref("EarendelInterfaceScale")).toBe(125);
  });

  it("survives a reload from storage, dropping keys it does not know and bad values", () => {
    localStorage.setItem("earendel.prefs", JSON.stringify({ EarendelDensity: "compact", Other: 1, EarendelCodeSize: "big" }));
    usePrefs.getState().load();
    expect(pref("EarendelDensity")).toBe("compact");
    expect(pref("EarendelCodeSize")).toBe(14);
    expect(usePrefs.getState().values).not.toHaveProperty("Other");
  });
});

describe("reset to defaults", () => {
  it("resets what the file carries and the last section, and keeps what never travels", () => {
    setPref("EarendelAccent", "plum");
    setPref("settingsLastSection", "voice");
    setPref("EarendelTerminalEnv", "FOO=1");
    setPref("EarendelLanguage", "it");
    resetPrefs();
    expect(pref("EarendelAccent")).toBe("earendel");
    expect(pref("settingsLastSection")).toBe("");
    expect(pref("EarendelTerminalEnv")).toBe("FOO=1");
    expect(pref("EarendelLanguage")).toBe("it");
  });
});

// The window's own state today's app remembers (Workspace.swift, ChatPanelHost.swift, ModelSearch.swift,
// ProviderAccounts.swift): the same keys, defaults and limits, so session 7 can move them and the host keep them.
describe("the window's remembered state", () => {
  it("starts as today's app: terminal shown, sidebar 260, panel 320, terminal 220, no tabs", () => {
    expect(pref("EarendelTerminalShown")).toBe(true);
    expect(pref("EarendelSidebarWidth")).toBe(260);
    expect(pref("EarendelPanelWidth")).toBe(320);
    expect(pref("EarendelTerminalHeight")).toBe(220);
    expect(pref("EarendelSessionTabs")).toEqual([]);
    expect(pref("EarendelSessionSelected")).toBe(0);
    expect(pref("EarendelPanelTabs")).toEqual([]);
    expect(pref("EarendelPanelSelected")).toBe("");
    expect(pref("EarendelAddedModels")).toEqual([]);
    expect(pref("EarendelChatGPTPlanWelcomed")).toBe(false);
  });

  it("keeps sizes within today's ranges, as today's app clamps them", () => {
    setPref("EarendelSidebarWidth", 100);
    setPref("EarendelPanelWidth", 2000);
    setPref("EarendelTerminalHeight", 900);
    expect([pref("EarendelSidebarWidth"), pref("EarendelPanelWidth"), pref("EarendelTerminalHeight")]).toEqual([200, 760, 640]);
    setPref("EarendelTerminalHeight", 300.5);
    expect(pref("EarendelTerminalHeight")).toBe(300.5);
  });

  it("knows today's side panels only", () => {
    expect(setPref("EarendelPanelSelected", "files")).toBe(true);
    expect(setPref("EarendelPanelSelected", "other" as never)).toBe(false);
    expect(pref("EarendelPanelSelected")).toBe("files");
  });

  it("never travels in the settings file nor goes back on reset, as today", () => {
    setPref("EarendelSessionTabs", ["c1", ""]);
    setPref("EarendelPanelTabs", ["files"]);
    setPref("EarendelTerminalHeight", 300);
    setPref("EarendelAddedModels", ["/Users/x/m.gguf"]);
    setPref("EarendelChatGPTPlanWelcomed", true);
    const keys = ["EarendelSessionTabs", "EarendelSessionSelected", "EarendelPanelTabs", "EarendelPanelSelected", "EarendelTerminalHeight", "EarendelAddedModels", "EarendelChatGPTPlanWelcomed"] as const;
    for (const k of keys) expect(PREFS[k]).toHaveProperty("travels", false);
    expect(Object.keys(JSON.parse(exportArchive()).settings)).toEqual([]);
    resetPrefs();
    expect(pref("EarendelSessionTabs")).toEqual(["c1", ""]);
    expect(pref("EarendelAddedModels")).toEqual(["/Users/x/m.gguf"]);
  });
});

describe("a browser storage that refuses (private window, full disk)", () => {
  it("never stops a choice: it holds for this window, and the host still gets the ones it keeps", async () => {
    const host = await hostPrefsInTest({ EarendelTheme: "earendel" });
    const refuse = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    try {
      expect(setPref("EarendelDensity", "compact")).toBe(true);
      expect(pref("EarendelDensity")).toBe("compact");
      expect(setPref("EarendelTheme", "nord")).toBe(true);
      await vi.waitFor(() => expect(host.sent).toEqual([{ EarendelTheme: "nord" }]));
      expect(pref("EarendelTheme")).toBe("nord");
    } finally {
      refuse.mockRestore();
    }
  });
});

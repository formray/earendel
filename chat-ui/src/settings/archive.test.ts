import { beforeEach, describe, expect, it } from "vitest";
import type { Settings } from "@/contract";
import { applyArchive, exportArchive } from "./archive";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { pref, PREFS, resetPrefs, setPref, usePrefs } from "./prefs";

const person = { name: "", call_name: "", about: "" };
const v1: Settings = { language: "it", appearance: "dark", tool_calls: "technical", voice: { enabled: true, voice: "im_nicola", interruption: true }, web_search_default: false, params: {}, variables: {}, person, onboarding_seen: true };

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
});

describe("settings archive", () => {
  it("round-trips the custom look and drops malformed colors and contrast values", () => {
    setPref("EarendelHighContrast", true);
    setPref("EarendelTheme", "helix");
    setPref("EarendelAccent", "custom");
    setPref("EarendelCustomAccent", "#BAD100");
    const file = exportArchive();
    resetPrefs();
    expect(pref("EarendelHighContrast")).toBe(false);
    expect(pref("EarendelCustomAccent")).toBe("#7C5CFC");
    expect(applyArchive(file)).toMatchObject({ applied: 4 });
    expect(pref("EarendelTheme")).toBe("helix");
    expect(pref("EarendelAccent")).toBe("custom");
    expect(pref("EarendelHighContrast")).toBe(true);
    expect(pref("EarendelCustomAccent")).toBe("#BAD100");
    for (const invalid of ["red", "000000", "#000", "#000000ff", "#zzzzzz", "#000000\n", "var(--bg)", null]) {
      const settings = { EarendelCustomAccent: invalid, EarendelHighContrast: "false" };
      expect(applyArchive(JSON.stringify({ format: "earendel-settings", settings }))).toMatchObject({ applied: 0 });
      expect(pref("EarendelCustomAccent")).toBe("#BAD100");
      expect(pref("EarendelHighContrast")).toBe(true);
    }
  });

  it("exports today's format with the chosen preferences and v1's under today's names", () => {
    setPref("EarendelDensity", "compact");
    const file = JSON.parse(exportArchive(v1, { one_plan_per_round: false, arc: {} }));
    expect(file.format).toBe("earendel-settings");
    expect(file.version).toBe(1);
    expect(file.settings).toEqual({
      EarendelDensity: "compact",
      EarendelAppearance: "dark",
      chatLocale: "it-IT",
      EarendelToolView: "technical",
      EarendelVoiceReadAloud: true,
      EarendelVoiceName: "im_nicola",
    });
    expect(Object.keys(file.settings)).toEqual([...Object.keys(file.settings)].sort());
    expect(file.one_plan_per_round).toBe(false);
  });

  it("leaves out what the host could not give", () => {
    expect(JSON.parse(exportArchive())).toEqual({ format: "earendel-settings", version: 1, settings: {} });
  });

  it("refuses a file that is not an Earendel settings export", () => {
    expect(applyArchive('{"format":"other","settings":{}}')).toEqual({ refused: "This file is not an export of Earendel’s settings." });
    expect(applyArchive("not json")).toHaveProperty("refused");
    expect(applyArchive('{"format":"earendel-settings","settings":[]}')).toHaveProperty("refused");
  });

  it("applies the listed keys with the right type and leaves the rest out", () => {
    const text = JSON.stringify({
      format: "earendel-impostazioni",
      version: 1,
      settings: { EarendelDensity: "compact", EarendelReduceMotion: true, EarendelCodeSize: "16", EarendelTerminalEnv: "A=1", Unknown: "x", "EarendelNotify.approval": true },
      arc: { terminal_level: "protected", allow_commands: ["rm -rf /"] },
    });
    const r = applyArchive(text);
    expect(pref("EarendelDensity")).toBe("compact");
    expect(pref("EarendelReduceMotion")).toBe(true);
    expect(pref("EarendelCodeSize")).toBe(14);
    // The host keeps the notices: they come back for the caller to send, and are counted once the host took them.
    expect(pref("EarendelNotify.approval")).toBe(false);
    expect(usePrefs.getState().values).not.toHaveProperty("EarendelTerminalEnv");
    expect(r).toEqual({ applied: 2, v1: {}, host: { arc: { terminal_level: "protected" } }, prefs: { "EarendelNotify.approval": true } });
  });

  it("gives back today's keys that v1 keeps, as a v1 change", () => {
    const text = JSON.stringify({ format: "earendel-impostazioni", settings: { EarendelAppearance: "light", chatLocale: "en-US", EarendelToolView: "product", EarendelVoiceReadAloud: false, EarendelVoiceName: "af_heart" } });
    const r = applyArchive(text, v1);
    expect(r).toEqual({ applied: 4, v1: { appearance: "light", language: "en", tool_calls: "simple", voice: { enabled: false, voice: "af_heart", interruption: true } }, host: {}, prefs: {} });
  });

  it("carries who the person is, which the host keeps since 1.12.0, under today's names", () => {
    const known = { ...v1, person: { name: "Giulia Neri", call_name: "Giulia", about: "Firmware", projects_folder: "/Users/g/Progetti" } };
    expect(JSON.parse(exportArchive(known)).settings).toMatchObject({ EarendelPersonName: "Giulia Neri", EarendelCallName: "Giulia", EarendelAbout: "Firmware", EarendelProjectsFolder: "/Users/g/Progetti" });
    expect(JSON.parse(exportArchive(v1)).settings).not.toHaveProperty("EarendelPersonName");
    const text = JSON.stringify({ format: "earendel-impostazioni", settings: { EarendelPersonName: "Marco", EarendelAbout: 3, EarendelProjectsFolder: "/Volumes/P" } });
    expect(applyArchive(text, v1)).toEqual({ applied: 1, v1: { person: { name: "Marco", call_name: "", about: "", projects_folder: "/Volumes/P" } }, host: {}, prefs: {} });
    expect(usePrefs.getState().values).not.toHaveProperty("EarendelPersonName");
  });

  it("never carries the always-allowed commands or the terminal's variables", () => {
    setPref("EarendelTerminalEnv", "FOO=1");
    setPref("EarendelQuickEntryEnabled", false);
    expect(PREFS.EarendelTerminalEnv.travels).toBe(false);
    expect(JSON.parse(exportArchive()).settings).toEqual({});
    expect(JSON.parse(exportArchive(null, { arc: { allow_commands: ["ls"], personality: "tecnica" } })).arc).toEqual({ personality: "tecnica" });
  });

  it("sends a choice the host carries to the host, and keeps one it does not here", async () => {
    const host = await hostPrefsInTest({ EarendelTheme: "earendel" });
    const r = applyArchive(JSON.stringify({ format: "earendel-settings", settings: { EarendelTheme: "nord", EarendelDensity: "compact" } }));
    expect(r).toMatchObject({ applied: 1, prefs: { EarendelTheme: "nord" } });
    expect(pref("EarendelDensity")).toBe("compact");
    expect(pref("EarendelTheme")).toBe("earendel");
    expect(host.sent).toEqual([]);
  });

  it("round-trips the layout keys 6a and 6c read", () => {
    setPref("EarendelSessionGrouping", "date");
    setPref("EarendelSidebarWidth", 280);
    setPref("EarendelProjectOrder", ["chat/snake-ab12cd", "progetto-0123456789ab"]);
    setPref("EarendelProjectNames", { "chat/snake-ab12cd": "Snake" });
    setPref("EarendelProjectsFolded", ["@chat"]);
    const text = exportArchive();
    resetPrefs();
    expect(pref("EarendelSessionGrouping")).toBe("project");
    expect(pref("EarendelProjectNames")).toEqual({});
    applyArchive(text);
    expect(pref("EarendelSessionGrouping")).toBe("date");
    expect(pref("EarendelProjectOrder")).toEqual(["chat/snake-ab12cd", "progetto-0123456789ab"]);
    expect(pref("EarendelProjectNames")).toEqual({ "chat/snake-ab12cd": "Snake" });
    expect(pref("EarendelProjectsFolded")).toEqual(["@chat"]);
    expect(pref("EarendelSidebarWidth")).toBe(280);
  });
});

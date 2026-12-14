import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { ApiError } from "@/api/client";
import { useStore } from "@/state/store";
import { Footer } from "./Footer";
import { loadHostPrefs, pref, usePrefs } from "./prefs";

// The footer's export, import and reset carry Arc's own choices through the host's /arc-settings,
// as today's SettingsArchive does: what differs from the defaults goes in the file; a file is read
// whole; «Always allowed» stays this Mac's unless the person removes it on reset.

const host = vi.hoisted(() => ({ arc: {} as Record<string, unknown>, dev: {} as Record<string, unknown>, prefs: {} as Record<string, unknown> | null, calls: [] as string[], toasts: [] as string[], hold: false }));
vi.mock("@/state/store", async (real) => {
  const m = await real<typeof import("@/state/store")>();
  return {
    ...m,
    toast: (text: string) => host.toasts.push(text),
    api: () => ({
      patchSettings: async (p: Partial<Settings>) => ({ ...m.useStore.getState().settings!, ...p }),
      request: async (method: string, path: string, body?: Record<string, unknown>) => {
        host.calls.push(body ? `${method} ${path} ${JSON.stringify(body)}` : `${method} ${path}`);
        // The developer job's settings (contract 1.19.0): `{engine, delegate}` as a job reads them.
        if (path === "/developer-settings") return (host.dev = { ...host.dev, ...body });
        // The choices the shell and the host read (contract 1.21.0); null is a host before it.
        if (path === "/preferences") {
          if (!host.prefs) throw new ApiError(404, "not_found", "not found");
          return (host.prefs = { ...host.prefs, ...body });
        }
        // A host started by the shell holds a loosening change for the person's yes (contract 1.15.0).
        if (method === "PATCH" && host.hold && body?.terminal_level === "open") throw new ApiError(409, "needs_confirmation", "Confirm in Earendel.", { change_id: "c-1" });
        if (method === "PATCH") host.arc = { ...host.arc, ...body };
        return host.arc;
      },
    }),
  };
});

const saved = vi.fn(async (o: { text: string }) => (o.text ? "/tmp/x.json" : null));
const v1 = { appearance: "dark", language: "en", tool_calls: "technical", voice: { enabled: false, voice: null }, person: { name: "", call_name: "", about: "" } } as unknown as Settings;

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  host.prefs = { EarendelTerminalEnv: "JAVA_HOME=/opt/java" };
  await loadHostPrefs();
  host.arc = { terminal_level: "ask", personality: "tecnica", allow_commands: ["ls", "git status"] };
  host.dev = { engine: "tools", delegate: true };
  host.calls = [];
  host.toasts = [];
  host.hold = false;
  saved.mockClear();
  useStore.setState({ settings: v1 });
  (window as { earendelShell?: unknown }).earendelShell = { saveFile: saved };
});
afterEach(() => {
  cleanup();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const patches = () => host.calls.filter((c) => c.startsWith("PATCH /arc-settings"));
const importText = async (text: string) => {
  const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
  await act(async () => fireEvent.change(input, { target: { files: [new File([text], "s.json", { type: "application/json" })] } }));
  await act(async () => {});
};

describe("the settings footer and Arc's choices", () => {
  it("exports Arc's choices that differ from the defaults, without the allowed commands", async () => {
    render(<Footer />);
    await click("Export the settings");
    const file = JSON.parse(saved.mock.calls[0]![0].text) as { arc: Record<string, unknown> };
    expect(file.arc).toEqual({ terminal_level: "ask", personality: "tecnica" });
  });

  it("imports a file's Arc choices whole and keeps this Mac's allowed commands", async () => {
    host.arc = { terminal_level: "open", allow_commands: ["ls", "git status"] };
    render(<Footer />);
    const text = JSON.stringify({ format: "earendel-settings", version: 1, settings: {}, arc: { personality: "calorosa", terminal_level: "protected", allow_commands: ["rm"] } });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    await act(async () => fireEvent.change(input, { target: { files: [new File([text], "s.json", { type: "application/json" })] } }));
    await act(async () => {});
    const [patch] = patches();
    expect(patch).toContain('"personality":"calorosa"');
    expect(patch).toContain('"terminal_level":"protected"');
    expect(patch).not.toContain("allow_commands");
    expect(host.arc.allow_commands).toEqual(["ls", "git status"]);
    expect(host.toasts).toEqual(["2 settings imported."]);
  });

  it("resets Arc's choices and keeps the allowed commands unless the person removes them", async () => {
    render(<Footer />);
    await click("Reset to defaults");
    await click("Reset");
    // Back to Open would loosen: without the app that part stays, the rest goes back.
    expect(host.arc).toMatchObject({ terminal_level: "ask", personality: "", allow_commands: ["ls", "git status"] });
    expect(patches()[0]).not.toContain("allow_commands");

    host.arc = { terminal_level: "ask", allow_commands: ["ls"] };
    await click("Reset to defaults");
    await act(async () => fireEvent.click(screen.getByRole("checkbox", { name: "Also remove the 1 always-allowed command" })));
    await click("Reset");
    expect(host.arc.allow_commands).toEqual([]);
  });

  it("says when the app is needed to loosen Arc's limits back to the defaults", async () => {
    render(<Footer />);
    await click("Reset to defaults");
    await click("Reset");
    expect(host.toasts.at(-1)).toBe("Settings reset to defaults. Arc’s terminal and approvals were not loosened: that is confirmed in Earendel’s app.");
  });

  it("asks the app to confirm loosening back to the defaults, after resetting the rest", async () => {
    const confirmChange = vi.fn(async () => {
      host.arc = { ...host.arc, terminal_level: "open" };
      return true;
    });
    (window as { earendelShell?: unknown }).earendelShell = { saveFile: saved, confirmChange };
    host.hold = true;
    render(<Footer />);
    await click("Reset to defaults");
    await click("Reset");
    expect(confirmChange).toHaveBeenCalledWith("c-1");
    expect(host.arc).toMatchObject({ terminal_level: "open", personality: "" });
    expect(host.toasts.at(-1)).toBe("Settings reset to defaults.");
  });

  it("counts what an import applied when the app is needed for the part that loosens", async () => {
    render(<Footer />);
    const text = JSON.stringify({ format: "earendel-settings", version: 1, settings: {}, arc: { personality: "calorosa", approval_minutes: 15 } });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    await act(async () => fireEvent.change(input, { target: { files: [new File([text], "s.json", { type: "application/json" })] } }));
    await act(async () => {});
    expect(host.arc).toMatchObject({ personality: "calorosa", approval_minutes: 15, terminal_level: "ask" });
    expect(host.toasts).toEqual(["2 settings imported. Arc’s choices in the file that loosen its limits were not applied: that is confirmed in Earendel’s app."]);
  });
});

// The project engine («One-plan-per-round development») goes through the host's /developer-settings
// (contract 1.19.0), as today's SettingsArchive writes `one_plan_per_round`.
describe("the settings footer and the project engine", () => {
  it("exports the engine as today's one_plan_per_round", async () => {
    host.dev = { engine: "plan", delegate: true };
    render(<Footer />);
    await click("Export the settings");
    expect(JSON.parse(saved.mock.calls[0]![0].text).one_plan_per_round).toBe(true);
  });

  it("imports a file's engine when it differs, and counts it", async () => {
    render(<Footer />);
    await importText(JSON.stringify({ format: "earendel-settings", version: 1, settings: {}, one_plan_per_round: true }));
    expect(host.calls).toContain('PATCH /developer-settings {"engine":"plan"}');
    expect(host.toasts).toEqual(["1 settings imported."]);
    host.calls = [];
    host.toasts = [];
    await importText(JSON.stringify({ format: "earendel-settings", version: 1, settings: {}, one_plan_per_round: true }));
    expect(host.calls.filter((c) => c.startsWith("PATCH /developer-settings"))).toEqual([]);
    expect(host.toasts).toEqual(["0 settings imported."]);
  });

  it("puts the engine back to the tools on reset", async () => {
    host.dev = { engine: "plan", delegate: true };
    render(<Footer />);
    await click("Reset to defaults");
    expect(screen.queryByText(/project engine is not reset/)).toBeNull();
    await click("Reset");
    expect(host.dev.engine).toBe("tools");
  });
});

// B.4: notices, shortcuts, archiving, workspace and dictation live in the host's /preferences (contract 1.21.0).
describe("the settings footer and the choices the host keeps", () => {
  const prefsPatches = () => host.calls.filter((c) => c.startsWith("PATCH /preferences"));

  it("imports them in one change, counted once the host took it, never the terminal's variables", async () => {
    render(<Footer />);
    await importText(JSON.stringify({ format: "earendel-settings", version: 1, settings: { EarendelDensity: "compact", EarendelAutoArchiveDays: 30, "EarendelNotify.approval": true, EarendelTerminalEnv: "A=1", EarendelVoiceMaxSeconds: 45 } }));
    expect(prefsPatches()).toEqual(['PATCH /preferences {"EarendelAutoArchiveDays":30,"EarendelNotify.approval":true}']);
    expect(pref("EarendelAutoArchiveDays")).toBe(30);
    expect(pref("EarendelTerminalEnv")).toBe("JAVA_HOME=/opt/java");
    expect(host.toasts).toEqual(["3 settings imported."]);
  });

  it("says they were not applied when the host does not keep them, and counts the rest", async () => {
    host.prefs = null;
    await loadHostPrefs();
    render(<Footer />);
    await importText(JSON.stringify({ format: "earendel-settings", version: 1, settings: { EarendelDensity: "compact", EarendelAutoArchiveDays: 30 } }));
    expect(prefsPatches()).toEqual([]);
    expect(pref("EarendelAutoArchiveDays")).toBe(0);
    expect(host.toasts).toEqual(["1 settings imported. The choices in the file that Earendel’s host keeps were not applied: Earendel’s host does not keep them yet; nothing has been changed."]);
  });

  it("resets them by sending each first choice, and keeps the terminal's variables", async () => {
    host.prefs = { ...host.prefs, EarendelAutoArchiveDays: 30, keepMacAwakeWhileArcWorks: false };
    await loadHostPrefs();
    render(<Footer />);
    await click("Reset to defaults");
    await click("Reset");
    const sent = JSON.parse(prefsPatches()[0]!.replace("PATCH /preferences ", ""));
    expect(sent).toMatchObject({ EarendelAutoArchiveDays: 0, keepMacAwakeWhileArcWorks: true, EarendelShortcuts: {}, EarendelRepoExcludes: ["node_modules", ".build", "build", "target", "Library", ".Trash"] });
    expect(Object.keys(sent)).toHaveLength(15);
    expect(sent).not.toHaveProperty("EarendelTerminalEnv");
    expect(pref("EarendelAutoArchiveDays")).toBe(0);
    expect(pref("EarendelTerminalEnv")).toBe("JAVA_HOME=/opt/java");
    expect(host.toasts[0]).toMatch(/^Settings reset to defaults\./);
    expect(host.toasts[0]).not.toContain("Notices");
  });
});

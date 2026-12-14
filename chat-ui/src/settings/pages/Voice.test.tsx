import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "../hostPrefsInTest";
import { usePrefs } from "../prefs";
import { recordingLength, Voice } from "./Voice";

// Settings › Voice › Reading aloud: «Listen» reads one sentence in the chosen voice (VoicePreview.swift)
// through v1 `POST /voice/speak`, with read-aloud on or off.

const played: { stop: () => void; end?: () => void }[] = [];
vi.mock("../playWav", () => ({
  playWav: (_: Blob, ended: () => void) => {
    const p = { stop: vi.fn(), end: ended };
    played.push(p);
    return p.stop;
  },
}));

const settings = (voice: string | null) => ({ language: "en", voice: { enabled: false, voice } }) as unknown as Settings;
const listen = () => screen.getByRole("button", { name: /^(Listen|Stop)/ });
const show = (speak: ChatApi["speak"], voice: string | null = "af_heart") => {
  useStore.setState({ api: { speak } as Partial<ChatApi> as ChatApi, settings: settings(voice) });
  render(<Voice sub={1} title="Voice" summary="" />, { wrapper: Tooltip.Provider });
};

beforeEach(() => (played.length = 0));
afterEach(cleanup);

describe("Settings › Voice › Listen", () => {
  it("reads the sample in the chosen voice's own language, and stops on a second press", async () => {
    const speak = vi.fn(async () => new Blob(["RIFF"]));
    show(speak);
    expect(screen.queryByText(/not reachable from this window yet/)).toBeNull();
    await act(async () => fireEvent.click(listen()));
    expect(speak).toHaveBeenCalledWith({ text: "Hi, I'm Arc. This is how I read your answers.", voice: "af_heart", speed: 1 });
    expect(listen().textContent).toBe("Stop");
    await act(async () => fireEvent.click(listen()));
    expect(played[0]!.stop).toHaveBeenCalled();
    expect(listen().textContent).toBe("Listen");
  });

  it("an Italian voice reads the Italian sentence, and the button comes back when the sample ends", async () => {
    const speak = vi.fn(async () => new Blob(["RIFF"]));
    show(speak, "im_nicola");
    await act(async () => fireEvent.click(listen()));
    expect(speak).toHaveBeenCalledWith({ text: "Ciao, sono Arc. Così leggo le tue risposte.", voice: "im_nicola", speed: 1 });
    act(() => played[0]!.end!());
    expect(listen().textContent).toBe("Listen");
  });

  it("says the host's reason when there is no voice, and that the engine is not answering when nothing answers", async () => {
    show(vi.fn(async () => Promise.reject(new ApiError(503, "voice_unavailable", "There is no voice in this app."))));
    await act(async () => fireEvent.click(listen()));
    expect(screen.getByText("There is no voice in this app.")).toBeTruthy();
    cleanup();
    show(vi.fn(async () => Promise.reject(new TypeError("Failed to fetch"))));
    await act(async () => fireEvent.click(listen()));
    expect(screen.getByText("The voice engine is not answering: try again shortly.")).toBeTruthy();
  });
});

// The coordinator (6c on 0.5: «1 seconds»): a count of one says the singular; 60 s reads «1 minute».
describe("Settings › Voice › Maximum recording length", () => {
  it("says «1 minute», not «1 minutes», in English and Italian", () => {
    expect([0, 30, 60, 120, 300].map((s) => recordingLength("en", s))).toEqual(["No limit", "30 seconds", "1 minute", "2 minutes", "5 minutes"]);
    expect([60, 120].map((s) => recordingLength("it", s))).toEqual(["1 minuto", "2 minuti"]);
  });
});

// Settings › Voice › Dictation shortcut (0.5's recorder, ⌘D): the key of Quick Entry's microphone. In the app it is
// recorded here as in Settings › Shortcuts (the shell writes the host's map); in a plain browser there is no panel.
describe("Settings › Voice › Dictation shortcut", () => {
  let host: Awaited<ReturnType<typeof hostPrefsInTest>>;
  const setShortcuts = vi.fn(async (_map: Record<string, string>) => void (host.saved = { ...host.saved, EarendelShortcuts: { dictation: "shift+command+38" } }));
  const dictation = () => render(<Voice sub={0} title="Voice" summary="" />, { wrapper: Tooltip.Provider });

  beforeEach(async () => {
    localStorage.clear();
    usePrefs.getState().load();
    host = await hostPrefsInTest();
    setShortcuts.mockClear();
    (window as { earendelShell?: unknown }).earendelShell = { setShortcuts, recordingShortcut: async () => {} };
  });
  afterEach(() => void delete (window as { earendelShell?: unknown }).earendelShell);

  it("shows ⌘D and records a new key through the shell", async () => {
    dictation();
    const button = screen.getByRole("button", { name: "Dictation shortcut" });
    expect(button.textContent).toBe("⌘D");
    act(() => fireEvent.click(button));
    await act(async () => void fireEvent.keyDown(button, { code: "KeyJ", key: "j", metaKey: true, shiftKey: true }));
    expect(setShortcuts.mock.calls[0]![0]).toMatchObject({ dictation: "Shift+Cmd+J", newSession: "Cmd+N" });
    expect(host.sent).toEqual([]);
    expect(screen.getByRole("button", { name: "Dictation shortcut" }).textContent).toBe("⇧⌘J");
  });

  it("can have no key: the microphone stays in the panel", async () => {
    dictation();
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "No shortcut" })));
    expect(setShortcuts.mock.calls[0]![0]).toMatchObject({ dictation: "" });
  });

  it("is the app's only in a plain browser", () => {
    delete (window as { earendelShell?: unknown }).earendelShell;
    dictation();
    expect(screen.queryByRole("button", { name: "Dictation shortcut" })).toBeNull();
    screen.getByText("In the Earendel app");
  });
});

// Settings › Voice › Dictation (0.5: `EarendelVoiceDictation`, written by the introduction's voice answer): off hides
// the composer's microphone and Quick Entry's, and its key; 0.6 had nothing that wrote it.
describe("Settings › Voice › Dictation on or off", () => {
  let host: Awaited<ReturnType<typeof hostPrefsInTest>>;
  beforeEach(async () => {
    localStorage.clear();
    usePrefs.getState().load();
    host = await hostPrefsInTest();
  });

  it("is on by default and turning it off stores it in the host", async () => {
    render(<Voice sub={0} title="Voice" summary="" />, { wrapper: Tooltip.Provider });
    const toggle = screen.getByRole("switch", { name: "Dictation" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    await act(async () => void fireEvent.click(toggle));
    expect(host.sent).toEqual([{ EarendelVoiceDictation: false }]);
    expect(usePrefs.getState().values.EarendelVoiceDictation).toBe(false);
  });
});

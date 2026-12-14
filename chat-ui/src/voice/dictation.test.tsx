import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { SystemInfo } from "@/contract";
import { hostPrefsInTest } from "@/settings/hostPrefsInTest";
import { usePrefs } from "@/settings/prefs";
import { useStore } from "@/state/store";
import { Dictate } from "@/ui/Dictate";
import { insertDictated } from "./dictation";
import { voiceError, voiceSides } from "./voice";

const t = (s: string) => s;

/** The microphone and recorder as WebKit gives them: one track, a recording in audio/mp4. */
function fakeMic() {
  const track = { readyState: "live", stop: vi.fn(() => void (track.readyState = "ended")) };
  const stream = { getTracks: () => [track], getAudioTracks: () => [track] } as unknown as MediaStream;
  const getUserMedia = vi.fn(() => Promise.resolve(stream));
  Object.defineProperty(navigator, "mediaDevices", { value: { getUserMedia }, configurable: true });
  class Recorder {
    state = "inactive";
    mimeType = "audio/mp4";
    ondataavailable: ((e: { data: Blob }) => void) | null = null;
    onstop: (() => void) | null = null;
    start() {
      this.state = "recording";
    }
    stop() {
      this.state = "inactive";
      this.ondataavailable?.({ data: new Blob(["sound"], { type: "audio/mp4" }) });
      this.onstop?.();
    }
  }
  vi.stubGlobal("MediaRecorder", Recorder);
  return { track, getUserMedia };
}

const system = (voice?: { dictation: boolean; speech: boolean }) => ({ protocol: "1.26.0", host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], ...(voice ? { voice } : {}) }) as SystemInfo;

async function show(transcribe: ChatApi["transcribe"], voice = { dictation: true, speech: true }, prefs: Record<string, unknown> = {}) {
  const onWords = vi.fn();
  useStore.setState({ api: { transcribe } as unknown as ChatApi, system: system(voice), toast: undefined });
  await hostPrefsInTest(prefs);
  render(
    <Tooltip.Provider>
      <Dictate onWords={onWords} />
    </Tooltip.Provider>,
  );
  return onWords;
}

describe("dictation in the composer (inventory 2.14, protocol 1.26.0)", () => {
  beforeEach(() => {
    localStorage.clear();
    usePrefs.getState().load();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("records, sends the recording as made, puts the words in the message and closes the microphone", async () => {
    const mic = fakeMic();
    const transcribe = vi.fn(() => Promise.resolve({ text: " Hello there " }));
    const onWords = await show(transcribe);
    fireEvent.click(screen.getByRole("button", { name: "Dictate" }));
    await screen.findByRole("button", { name: "Stop dictating" });
    expect(mic.getUserMedia).toHaveBeenCalledWith({ audio: true });
    fireEvent.click(screen.getByRole("button", { name: "Stop dictating" }));
    await waitFor(() => expect(onWords).toHaveBeenCalledWith("Hello there"));
    const sent = (transcribe.mock.calls[0] as unknown as [Blob])[0];
    expect(sent.type).toBe("audio/mp4");
    expect(mic.track.readyState).toBe("ended");
    expect(screen.getByRole("button", { name: "Dictate" })).toBeTruthy();
  });

  it("stops by itself after Settings › Voice's limit; 0 is no limit", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    fakeMic();
    const transcribe = vi.fn(() => Promise.resolve({ text: "done" }));
    await show(transcribe, undefined, { EarendelVoiceMaxSeconds: 30 });
    fireEvent.click(screen.getByRole("button", { name: "Dictate" }));
    await screen.findByRole("button", { name: "Stop dictating" });
    await act(() => vi.advanceTimersByTimeAsync(29_000));
    expect(transcribe).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(1_500));
    expect(transcribe).toHaveBeenCalledTimes(1);
  });

  it("says a refusal in the host's words, and the microphone still closes", async () => {
    const mic = fakeMic();
    const transcribe = vi.fn(() => Promise.reject(new ApiError(503, "voice_unavailable", "Dictation is still downloading (40%).")));
    await show(transcribe);
    fireEvent.click(screen.getByRole("button", { name: "Dictate" }));
    fireEvent.click(await screen.findByRole("button", { name: "Stop dictating" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe("Dictation is still downloading (40%)."));
    expect(mic.track.readyState).toBe("ended");
  });

  it("shows no microphone where the app has no dictation, or with Dictation off in Settings › Voice", async () => {
    fakeMic();
    await show(vi.fn(), { dictation: false, speech: true });
    expect(screen.queryByRole("button", { name: "Dictate" })).toBeNull();
    cleanup();
    await show(vi.fn(), undefined, { EarendelVoiceDictation: false });
    expect(screen.queryByRole("button", { name: "Dictate" })).toBeNull();
    cleanup();
    await show(vi.fn());
    expect(screen.getByRole("button", { name: "Dictate" })).toBeTruthy();
  });
});

describe("the voice's words and sides", () => {
  it("a host before 1.26.0 has no dictation and keeps Read Aloud's own fallback", () => {
    expect(voiceSides(system())).toEqual({ dictation: false, speech: true, known: false });
    expect(voiceSides(system({ dictation: true, speech: false }))).toEqual({ dictation: true, speech: false, known: true });
  });

  it("a refusal is said in words, never as a status", () => {
    expect(voiceError(new ApiError(502, "voice_failed", "Formato audio non supportato."), "listen", t)).toBe("Formato audio non supportato.");
    expect(voiceError(new ApiError(500, "http_500", "boom"), "listen", t)).toMatch(/^Arc can't listen right now/);
    expect(voiceError(new DOMException("no", "NotAllowedError"), "listen", t)).toMatch(/Privacy & Security › Microphone/);
    expect(voiceError(new Error("x"), "speak", t)).toMatch(/^Arc can't speak right now/);
  });

  it("puts the words at the caret, with a space on each side where needed", () => {
    expect(insertDictated("", "Hello", null)).toEqual({ text: "Hello", caret: 5 });
    expect(insertDictated("Say", "hello", null)).toEqual({ text: "Say hello", caret: 9 });
    expect(insertDictated("Say world", "hello", 3)).toEqual({ text: "Say hello world", caret: 9 });
  });
});

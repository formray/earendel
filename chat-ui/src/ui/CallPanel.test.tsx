import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SystemInfo } from "@/contract";
import { hostPrefsInTest } from "@/settings/hostPrefsInTest";
import { usePrefs } from "@/settings/prefs";
import { useStore } from "@/state/store";
import { VoiceCall } from "@/voice/call";
import { envelopeOf, useCall } from "@/voice/session";
import { gate } from "@/voice/mic";
import { CallButton, CallPanel } from "./CallPanel";

const system = (voice?: { dictation: boolean; speech: boolean }) => ({ protocol: "1.26.0", host_version: "0", ready: { host: true, engine: true, models: true }, reasons: [], ...(voice ? { voice } : {}) }) as SystemInfo;

/** A call whose microphone and voice are stand-ins: only its phases and levels matter to the panel. */
function standIn() {
  const mic = { stream: {} as MediaStream, now: () => ({ mic: 0, open: false, dead: false, plain: false }), speaking: vi.fn(), stop: vi.fn() };
  const call = new VoiceCall({
    openMic: () => Promise.resolve(mic),
    record: () => ({ stop: () => Promise.resolve(new Blob()) }),
    transcribe: () => Promise.resolve(""),
    send: () => Promise.resolve(),
    speak: () => Promise.resolve(new Blob()),
    play: () => ({ done: new Promise<void>(() => undefined), stop: vi.fn(), level: () => 0 }),
    interruption: () => true,
    lang: "en",
    onError: vi.fn(),
  });
  return { call, mic };
}

describe("voice mode in the composer (inventory 6.1)", () => {
  beforeEach(() => {
    localStorage.clear();
    usePrefs.getState().load();
    useCall.setState({ call: null, conversationId: null, sending: false, answer: null });
  });
  afterEach(() => {
    cleanup();
    useCall.getState().call?.end();
    useCall.setState({ call: null });
  });

  it("offers a call only where the app both listens and speaks, and Dictation is on", async () => {
    const view = async (voice?: { dictation: boolean; speech: boolean }, prefs: Record<string, unknown> = {}) => {
      cleanup();
      useStore.setState({ system: system(voice) });
      await hostPrefsInTest(prefs);
      render(
        <Tooltip.Provider>
          <CallButton conversation={null} />
        </Tooltip.Provider>,
      );
      return screen.queryByRole("button", { name: "Voice mode" });
    };
    expect(await view()).toBeNull();
    expect(await view({ dictation: true, speech: false })).toBeNull();
    expect(await view({ dictation: true, speech: true }, { EarendelVoiceDictation: false })).toBeNull();
    expect(await view({ dictation: true, speech: true })).toBeTruthy();
  });

  it("says what Arc is doing, and End call closes the microphone", async () => {
    const { call, mic } = standIn();
    useCall.setState({ call, conversationId: null });
    await act(() => call.start());
    render(<CallPanel />);
    expect(screen.getByRole("status").textContent).toBe("Listening…");
    fireEvent.click(screen.getByRole("button", { name: "End call" }));
    expect(mic.stop).toHaveBeenCalledWith("call_closed");
    expect(useCall.getState().call).toBeNull();
  });

  it("Escape ends the call too", async () => {
    const { call, mic } = standIn();
    useCall.setState({ call, conversationId: null });
    await act(() => call.start());
    render(<CallPanel />);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(mic.stop).toHaveBeenCalled();
  });
});

describe("the call's microphone and voice levels", () => {
  it("the gate opens on a voice over the room and stays open between syllables", () => {
    const s = { floor: 0, hold: 0, open: false };
    for (let i = 0; i < 20; i++) gate(s, 2e-3, 0.05); // a quiet room
    expect(s.open).toBe(false);
    expect(gate(s, 0.05, 0.05)).toBe(true); // a voice
    expect(gate(s, 2e-3, 0.05)).toBe(true); // between two syllables
    for (let i = 0; i < 12; i++) gate(s, 2e-3, 0.05);
    expect(s.open).toBe(false); // half a second later
  });

  it("never reads a quiet hum as a voice, however steady", () => {
    const s = { floor: 0, hold: 0, open: false };
    let opened = false;
    for (let i = 0; i < 200; i++) opened = gate(s, 5e-4, 0.05) || opened;
    expect(opened).toBe(false);
  });

  it("Arc's loudness is read 20 times a second from its own audio", () => {
    const rate = 1000;
    const data = new Float32Array(rate).map((_, i) => (i < rate / 2 ? 0.5 : 0));
    const env = envelopeOf(data, rate);
    expect(env.length).toBe(20);
    expect(env[0]).toBeCloseTo(0.5);
    expect(env[19]).toBe(0);
  });
});

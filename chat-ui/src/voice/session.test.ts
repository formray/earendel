import { act } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, Message } from "@/contract";
import { useStore } from "@/state/store";

// The call's microphone, a stand-in whose gate the test opens and closes.
const gateOpen = { now: false };
const mic = { stop: vi.fn() };
vi.mock("./mic", () => ({
  TICK: 0.05,
  openMic: () => Promise.resolve({ stream: {}, now: () => ({ mic: 0, open: gateOpen.now, dead: false, plain: false }), speaking: () => undefined, stop: mic.stop }),
}));
// What the person said goes through the composer's own submit: one deferred answer per call of it.
const submits: { text: string; conversation: Conversation | null; done: (id: string) => void }[] = [];
vi.mock("@/state/submit", () => ({
  submit: (conversation: Conversation | null, out: { text: string }) =>
    new Promise((resolve) => submits.push({ text: out.text, conversation, done: (id) => resolve({ conversationId: "c1", sent: { assistant: { id } } }) })),
}));

const { startCall, endCall, useCall } = await import("./session");

const conv = { id: "c1", title: "Call", created_at: 1, updated_at: 1, pinned: false, archived: false, seq: 1 } as Conversation;
const answer = (id: string, text: string, status = "done") => ({ id, role: "assistant", status, parts: [{ type: "text", text }] }) as unknown as Message;
function showAnswers(...messages: Message[]) {
  useStore.setState({ conv: { conversation: conv, messages: Object.fromEntries(messages.map((m) => [m.id, m])) } } as never);
}

/** Arc's voice: each sentence's audio plays for 100 ms. */
class FakeAudio {
  onplaying: (() => void) | null = null;
  onended: (() => void) | null = null;
  onerror: (() => void) | null = null;
  currentTime = 0;
  paused = true;
  volume = 1;
  muted = false;
  readyState = 4;
  error = null;
  play() {
    this.paused = false;
    setTimeout(() => this.onplaying?.(), 0);
    setTimeout(() => {
      this.paused = true;
      this.onended?.();
    }, 100);
    return Promise.resolve();
  }
  pause() {
    this.paused = true;
  }
}
class FakeRecorder {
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

/** The person speaks for half a second, then is quiet past the two seconds that end it. */
async function say() {
  gateOpen.now = true;
  await act(() => vi.advanceTimersByTimeAsync(500));
  gateOpen.now = false;
  await act(() => vi.advanceTimersByTimeAsync(2200));
}

describe("a voice call's turns (session)", () => {
  const spoken: string[] = [];
  const heard = ["What is two plus two?", "And times three?"];
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("Audio", FakeAudio);
    vi.stubGlobal("MediaRecorder", FakeRecorder);
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: () => "blob:x", revokeObjectURL: () => undefined }));
    spoken.length = 0;
    submits.length = 0;
    let n = 0;
    const api = {
      transcribe: () => Promise.resolve({ text: heard[n++] ?? "" }),
      speak: ({ text }: { text: string }) => {
        spoken.push(text);
        return Promise.resolve(new Blob(["wav"], { type: "audio/wav" }));
      },
      voiceLog: () => Promise.resolve(),
    };
    useStore.setState({ api: api as unknown as ChatApi, toast: undefined });
    showAnswers();
  });
  afterEach(() => {
    endCall();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("reads each answer once, and never the last one again while the next is on its way", async () => {
    startCall(conv);
    await act(() => vi.advanceTimersByTimeAsync(10));
    await say();
    expect(submits.map((s) => s.text)).toEqual(["What is two plus two?"]);
    submits[0]!.done("a1");
    showAnswers(answer("a1", "Four. That is all."));
    await act(() => vi.advanceTimersByTimeAsync(1000));
    expect(spoken).toEqual(["Four.", "That is all."]);
    expect(useCall.getState().call?.phase).toBe("listening");

    await say();
    expect(submits.map((s) => s.text)).toEqual(["What is two plus two?", "And times three?"]);
    // The chat changes while the second question is sent (the person's message arrives): nothing old is read.
    showAnswers(answer("a1", "Four. That is all."));
    await act(() => vi.advanceTimersByTimeAsync(500));
    expect(spoken).toEqual(["Four.", "That is all."]);
    // The answer is already over when its id comes back: it is read all the same.
    showAnswers(answer("a1", "Four. That is all."), answer("a2", "Twelve."));
    submits[1]!.done("a2");
    await act(() => vi.advanceTimersByTimeAsync(1000));
    expect(spoken).toEqual(["Four.", "That is all.", "Twelve."]);
    expect(submits[1]!.conversation?.id).toBe("c1");
  });

  it("ends when a page opens in place of a new chat, and the microphone closes", async () => {
    location.hash = "";
    startCall(null);
    await act(() => vi.advanceTimersByTimeAsync(10));
    location.hash = "#/memory";
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    expect(useCall.getState().call).toBeNull();
    expect(mic.stop).toHaveBeenCalled();
  });
});

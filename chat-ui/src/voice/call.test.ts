import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VoiceCall, type CallDeps, type Playback } from "./call";
import type { Mic } from "./mic";

/** A call on a fake microphone and voice, ticked by hand: `open` is what the gate says. */
function setup(over: Partial<CallDeps> = {}) {
  let now = 0;
  const gate = { open: false };
  const mic: Mic & { speakingNow: boolean; stopped: string | null } = {
    stream: {} as MediaStream,
    now: () => ({ mic: gate.open ? 0.1 : 0, open: gate.open, dead: false, plain: false }),
    speakingNow: false,
    speaking(on) {
      this.speakingNow = on;
    },
    stopped: null,
    stop(why) {
      this.stopped = why ?? "";
    },
  };
  const plays: { text: string; end: () => void; stopped: boolean }[] = [];
  const deps: CallDeps = {
    openMic: () => Promise.resolve(mic),
    record: () => ({ stop: () => Promise.resolve(new Blob(["voice"], { type: "audio/mp4" })) }),
    transcribe: vi.fn(() => Promise.resolve("What time is it?")),
    send: vi.fn(() => Promise.resolve()),
    speak: vi.fn((text: string) => Promise.resolve(new Blob([text], { type: "audio/wav" }))),
    play: (audio: Blob): Playback => {
      let end = () => {};
      const done = new Promise<void>((r) => (end = r));
      const p = { text: "", end, stopped: false };
      void audio.text().then((x) => (p.text = x));
      p.end = () => end();
      plays.push(p);
      return { done, stop: () => void (p.stopped = true), level: () => 0.2 };
    },
    interruption: () => true,
    lang: "en",
    onError: vi.fn(),
    clock: () => now,
    ...over,
  };
  const call = new VoiceCall(deps);
  // Ticks the call for `seconds`, the gate as given.
  const run = async (seconds: number, open: boolean) => {
    gate.open = open;
    for (let t = 0; t < seconds; t += 0.05) {
      now += 50;
      call.tick();
    }
    await flush();
  };
  return { call, deps, mic, plays, run };
}

const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

describe("a voice call (inventory 6.1)", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("listens, sends what the person said after a two-second pause, reads the answer sentence by sentence, then listens again", async () => {
    const { call, deps, plays, run } = setup();
    await call.start();
    expect(call.phase).toBe("listening");
    await run(1, true);
    expect(call.phase).toBe("hearing");
    await run(1.5, false);
    expect(call.phase).toBe("hearing");
    await run(0.6, false);
    expect(deps.transcribe).toHaveBeenCalledTimes(1);
    expect(deps.send).toHaveBeenCalledWith("What time is it?");
    expect(call.phase).toBe("thinking");
    call.feed("It is **ten**. The sun is", false);
    await flush();
    expect(deps.speak).toHaveBeenCalledWith("It is ten.");
    expect(call.phase).toBe("speaking");
    call.feed("It is **ten**. The sun is up.", true);
    plays[0]!.end();
    await flush();
    expect(deps.speak).toHaveBeenLastCalledWith("The sun is up.");
    plays[1]!.end();
    await flush();
    expect(call.phase).toBe("listening");
  });

  it("a short noise is not words: nothing is sent", async () => {
    const { call, deps, run } = setup();
    await call.start();
    await run(0.1, true);
    await run(2.2, false);
    expect(deps.transcribe).not.toHaveBeenCalled();
    expect(call.phase).toBe("listening");
  });

  it("speaking over Arc stops its voice and Arc listens, with interruption on", async () => {
    const { call, plays, run } = setup();
    await call.start();
    await run(1, true);
    await run(2.1, false);
    call.feed("One. Two. Three.", true);
    await flush();
    expect(call.phase).toBe("speaking");
    await run(0.4, true);
    expect(plays[0]!.stopped).toBe(true);
    expect(call.phase).toBe("hearing");
  });

  it("with interruption off the person's voice does not stop Arc", async () => {
    const { call, plays, run } = setup({ interruption: () => false });
    await call.start();
    await run(1, true);
    await run(2.1, false);
    call.feed("One. Two.", true);
    await flush();
    await run(1, true);
    expect(plays[0]!.stopped).toBe(false);
    expect(call.phase).toBe("speaking");
  });

  it("a refused voice says so and Arc listens; the answer stays in the chat", async () => {
    const { call, deps, run } = setup({ speak: vi.fn(() => Promise.reject(new Error("no voice"))) });
    await call.start();
    await run(1, true);
    await run(2.1, false);
    call.feed("One.", true);
    await flush();
    expect(deps.onError).toHaveBeenCalledWith(expect.any(Error), "speak");
    expect(call.phase).toBe("listening");
  });

  it("ending the call closes the microphone and stops Arc's voice", async () => {
    const { call, mic, plays, run } = setup();
    await call.start();
    await run(1, true);
    await run(2.1, false);
    call.feed("One. Two.", true);
    await flush();
    call.end();
    expect(mic.stopped).toBe("call_closed");
    expect(plays[0]!.stopped).toBe(true);
    expect(call.phase).toBe("ended");
  });
});

import type { VoiceLogLine } from "@/api/client";

/*
 * A call's microphone, as today's app made it (loader.js «Voice conversation microphone», final28):
 * - the microphone is asked with Apple's voice processing; a stream that stays below −100 dBFS for 3.5 s (the
 *   founder's Thunderbolt interface gave digital silence through the processing) is asked again without it,
 *   and if that is dead too the call says so instead of listening forever; after one dead processed stream,
 *   later calls in the page ask for the plain microphone at once;
 * - a gate passes the voice and gives zeros between words, so a room's noise never reads as speech: the
 *   room's floor falls at once and rises ≈3 dB a second, a voice ≈10 dB over it opens the gate;
 * - without the processing a gain lifts the voice to about −26 dBFS, and nothing cancels Arc's voice from
 *   the speakers, so the microphone is closed while Arc speaks (interrupting by voice needs the processing);
 * - its numbers (dBFS, gate, gain, which input) go to voice.log once a second; never what was said.
 */

export const TICK = 0.05; // seconds between two looks at the levels
const DEAD = 1e-5; // −100 dBFS
const DEAD_AFTER = 3.5; // seconds of a dead stream before asking again
const VOICE = 1e-3; // −60 dBFS: quieter is never speech, after the processing
const QUIET = 1e-4; // −80 dBFS: the same without it
const TARGET = 0.05; // −26 dBFS: where the gain puts a plain voice
const MAX_GAIN = 1000; // +60 dB at most
const OVER_FLOOR = 3.2; // ≈10 dB over the room's noise
const HOLD = 0.5; // the gate stays open between syllables
const ECHO_HOLD = 0.3; // and stays closed this long after Arc's voice stops
const PLAIN = { echoCancellation: false, noiseSuppression: false, autoGainControl: false };

export type GateState = { floor: number; hold: number; open: boolean };

/** The gate, one tick: `rms` the level heard, `dt` the seconds since the last tick, `least` the quietest voice. */
export function gate(state: GateState, rms: number, dt: number, least = VOICE): boolean {
  if (!(state.floor > 0)) state.floor = Math.max(rms, DEAD);
  if (rms < state.floor) state.floor = Math.max(rms, DEAD);
  else state.floor = Math.min(0.05, state.floor * Math.pow(2, dt * 0.5));
  const loud = rms > Math.max(state.floor * OVER_FLOOR, least);
  state.hold = loud ? HOLD : Math.max(0, state.hold - dt);
  state.open = loud || state.hold > 0;
  return state.open;
}

export const db = (v: number) => (v > 0 ? Math.round((200 * Math.log(v)) / Math.LN10) / 10 : -200);

export type MicNow = {
  /** The level heard (rms), 0 while closed for Arc's voice: the orb's listening ripple. */
  mic: number;
  /** The gate lets a voice through. */
  open: boolean;
  /** Nothing comes from the input, even after asking the other way. */
  dead: boolean;
  /** Captured without Apple's voice processing. */
  plain: boolean;
};

export type Mic = {
  /** The gated voice, for the recorder. */
  stream: MediaStream;
  now(): MicNow;
  /** Arc's voice plays: without the processing the microphone closes meanwhile. */
  speaking(on: boolean): void;
  stop(why?: string): void;
};

/** After one dead processed stream, later calls ask for the plain microphone at once (today's `processingDead`). */
let processingDead = false;

export async function openMic({ log, onEnded, ask = (c) => navigator.mediaDevices.getUserMedia(c) }: {
  log: (line: VoiceLogLine) => void;
  /** The input went away (unplugged, taken by macOS). */
  onEnded: (why: string) => void;
  ask?: (c: MediaStreamConstraints) => Promise<MediaStream>;
}): Promise<Mic> {
  const plainFirst = processingDead;
  let raw = await (plainFirst ? ask({ audio: PLAIN }).catch(() => ask({ audio: true })) : ask({ audio: true }));
  const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
  const ctx = new Ctor();
  if (ctx.state !== "running") await ctx.resume().catch(() => undefined);
  const analyser = ctx.createAnalyser();
  analyser.fftSize = 1024;
  const buffer = new Float32Array(analyser.fftSize);
  // The gate decides a tick late: the voice waits as long, so a word's start is not cut.
  const delay = ctx.createDelay(1);
  delay.delayTime.value = TICK + 0.02;
  const boost = ctx.createGain();
  const valve = ctx.createGain();
  valve.gain.value = 0;
  const destination = ctx.createMediaStreamDestination();
  delay.connect(boost);
  boost.connect(valve);
  valve.connect(destination);

  let source: MediaStreamAudioSourceNode | null = null;
  let plain = plainFirst;
  let dead = false;
  let deadFor = 0;
  let retried = false;
  let stopped = false;
  let speaking = false;
  let echo = 0;
  let gain = 1;
  let spoken = 0;
  let since = 0;
  let heardNow = 0;
  const state: GateState = { floor: 0, hold: 0, open: false };
  let last = performance.now();

  const attach = (stream: MediaStream) => {
    source?.disconnect();
    raw = stream;
    source = ctx.createMediaStreamSource(stream);
    source.connect(analyser);
    source.connect(delay);
    deadFor = 0;
    const input = stream.getAudioTracks()[0];
    input?.addEventListener("ended", () => raw === stream && end("ended"));
    const s = input?.getSettings?.() ?? {};
    log({ event: "open", plain, label: String(input?.label ?? "").slice(0, 80), channels: s.channelCount ?? 0, rate: s.sampleRate ?? 0, context: ctx.sampleRate });
  };
  const stopRaw = () => raw.getTracks().forEach((t) => t.stop());

  const tick = () => {
    if (stopped) return;
    const at = performance.now();
    const dt = Math.min(1, Math.max(0.001, (at - last) / 1000));
    last = at;
    analyser.getFloatTimeDomainData(buffer);
    let sum = 0;
    let peak = 0;
    for (const v of buffer) {
      sum += v * v;
      peak = Math.max(peak, Math.abs(v));
    }
    const rms = Math.sqrt(sum / buffer.length);
    echo = speaking ? ECHO_HOLD : Math.max(0, echo - dt);
    // A suspended context reads zeros too: only a running one can tell a dead stream.
    if (peak >= DEAD) {
      deadFor = 0;
      dead = false;
    } else if (ctx.state === "running") deadFor += dt;
    if (deadFor >= DEAD_AFTER && !retried) {
      retried = true;
      if (!plainFirst) processingDead = true;
      log({ event: "retry", plain: !plainFirst, after: Math.round(deadFor * 10) / 10 });
      stopRaw();
      ask(plainFirst ? { audio: true } : { audio: PLAIN }).then(
        (stream) => {
          if (stopped) return stream.getTracks().forEach((t) => t.stop());
          plain = !plainFirst;
          attach(stream);
        },
        () => {
          dead = true;
          log({ event: "dead", refused: true });
        },
      );
    } else if (deadFor >= DEAD_AFTER && !dead) {
      dead = true;
      log({ event: "dead", refused: false });
    }
    const closed = plain && echo > 0;
    heardNow = closed ? 0 : rms;
    const open = !closed && gate(state, rms, dt, plain ? QUIET : VOICE);
    // Without the processing nothing sets the level: the voice's own loudness (fast up, ≈3 dB a second down
    // while it speaks) decides the gain.
    if (plain && open && rms > state.floor * OVER_FLOOR) {
      spoken = Math.max(rms, spoken * Math.pow(0.5, dt * 0.5));
      gain = Math.min(MAX_GAIN, Math.max(1, TARGET / spoken));
    } else if (!plain) gain = 1;
    boost.gain.setTargetAtTime(gain, ctx.currentTime, 0.02);
    valve.gain.setTargetAtTime(open ? 1 : 0, ctx.currentTime, 0.01);
    state.open = open;
    since += dt;
    if (since >= 1) {
      since = 0;
      log({ event: "level", rms: db(rms), peak: db(peak), floor: db(state.floor), gain: Math.round(gain * 10) / 10, sent: db(open ? rms * gain : 0), open, plain, dead, speaking, running: ctx.state === "running" });
    }
  };

  attach(raw);
  const timer = setInterval(tick, TICK * 1000);

  function end(why?: string) {
    if (stopped) return;
    stopped = true;
    clearInterval(timer);
    stopRaw();
    source?.disconnect();
    destination.stream.getTracks().forEach((t) => t.stop());
    void ctx.close().catch(() => undefined);
    log(why ? { event: "stop", why } : { event: "stop" });
    if (why === "ended") onEnded(why);
  }

  return {
    stream: destination.stream,
    now: () => ({ mic: heardNow, open: state.open, dead, plain }),
    speaking: (on) => void (speaking = on),
    stop: end,
  };
}

/** Tests only: forget that a processed stream was dead in this page. */
export const forgetDeadProcessing = () => void (processingDead = false);

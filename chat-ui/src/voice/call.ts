import { speechText } from "@/state/speech";
import { TICK, type Mic } from "./mic";

/*
 * A voice call (inventory 6.1, today's Open WebUI call with Earendel's microphone): Arc listens; a pause of
 * two seconds ends what the person said (Open WebUI's rule); the words go as an ordinary message; the answer
 * is read sentence by sentence while it streams, the next sentence made while one plays; then Arc listens
 * again. With interruption on (Settings › Voice, `settings.voice.interruption`) speaking over Arc stops its
 * voice and Arc listens; the answer goes on in the chat. Without Apple's voice processing the microphone is
 * closed while Arc speaks, so only the orb stops it.
 */

export type Phase = "starting" | "listening" | "hearing" | "transcribing" | "thinking" | "speaking" | "ended";

export type Recording = { stop(): Promise<Blob> };
export type Playback = { done: Promise<void>; stop(): void; level(): number };

export type CallDeps = {
  openMic(): Promise<Mic>;
  record(stream: MediaStream): Recording;
  transcribe(audio: Blob): Promise<string>;
  /** Sends the words as the person's message; the answer comes back through `feed`. */
  send(text: string): Promise<void>;
  speak(text: string): Promise<Blob>;
  play(audio: Blob): Playback;
  interruption(): boolean;
  lang: "en" | "it";
  onError(e: unknown, side: "listen" | "speak" | "send"): void;
  clock?: () => number;
};

/** Seconds of quiet that end what the person said (Open WebUI's call: 2 s below its threshold). */
export const SILENCE_END = 2;
/** Less voice than this is a noise, not words. */
export const MIN_VOICE = 0.3;
/** Voice over Arc for this long stops its reading. */
export const INTERRUPT_AFTER = 0.3;

type Piece = { text: string; audio?: Promise<Blob> };

export class VoiceCall {
  phase: Phase = "starting";
  private mic: Mic | null = null;
  private recording: Recording | null = null;
  private voiced = 0;
  private quiet = 0;
  private over = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private last = 0;
  private round = 0;
  private queue: Piece[] = [];
  private playing: Playback | null = null;
  private said = 0;
  private answerDone = true;
  private listeners = new Set<() => void>();
  private readonly clock: () => number;

  constructor(private deps: CallDeps) {
    this.clock = deps.clock ?? (() => performance.now());
  }

  /** Read anew after each wait: the call may have ended meanwhile. */
  ended() {
    return this.phase === "ended";
  }

  subscribe(fn: () => void) {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }
  private set(phase: Phase) {
    if (this.phase === phase) return;
    this.phase = phase;
    this.mic?.speaking(phase === "speaking");
    this.listeners.forEach((f) => f());
  }

  /** The orb's levels: the voice heard while listening, Arc's while it speaks. */
  levels() {
    const now = this.mic?.now();
    return { mic: now?.mic ?? 0, out: this.playing?.level() ?? 0, dead: !!now?.dead };
  }

  async start() {
    try {
      this.mic = await this.deps.openMic();
    } catch (e) {
      this.deps.onError(e, "listen");
      this.end();
      return;
    }
    if (this.ended()) return this.mic.stop("call_closed");
    this.last = this.clock();
    this.timer = setInterval(() => this.tick(), TICK * 1000);
    this.set("listening");
  }

  /** One look at the microphone: starts and ends what the person says, and stops Arc when spoken over. */
  tick() {
    if (!this.mic || this.ended()) return;
    const at = this.clock();
    const dt = Math.min(1, Math.max(0.001, (at - this.last) / 1000));
    this.last = at;
    const { open } = this.mic.now();
    if (this.phase === "speaking") {
      this.over = open && this.deps.interruption() ? this.over + dt : 0;
      if (this.over >= INTERRUPT_AFTER) this.interrupt();
      return;
    }
    if (this.phase === "listening" && open) {
      this.recording = this.deps.record(this.mic.stream);
      this.voiced = this.quiet = 0;
      this.set("hearing");
    }
    if (this.phase !== "hearing") return;
    if (open) {
      this.voiced += dt;
      this.quiet = 0;
    } else this.quiet += dt;
    if (this.quiet >= SILENCE_END) void this.heard();
  }

  /** What the person said is over: its words, then the message. Too little voice was a noise. */
  private async heard() {
    const rec = this.recording;
    this.recording = null;
    const enough = this.voiced >= MIN_VOICE;
    const round = ++this.round;
    if (!rec) return;
    if (!enough) {
      void rec.stop();
      this.set("listening");
      return;
    }
    this.set("transcribing");
    try {
      const audio = await rec.stop();
      const words = (await this.deps.transcribe(audio)).trim();
      if (round !== this.round || this.ended()) return;
      if (!words) return this.set("listening");
      this.answerDone = false;
      this.queue = [];
      this.said = 0;
      this.set("thinking");
      try {
        await this.deps.send(words);
      } catch (e) {
        if (this.ended()) return;
        this.deps.onError(e, "send");
        this.answerDone = true;
        this.set("listening");
      }
    } catch (e) {
      if (round !== this.round || this.ended()) return;
      this.deps.onError(e, "listen");
      this.set("listening");
    }
  }

  /**
   * The answer so far (its text), and whether it is over: each whole sentence not yet read is read. While it
   * streams the last piece may be half a sentence, so it waits for the next text or the end.
   */
  feed(text: string, finished: boolean) {
    if (this.ended() || this.answerDone) return;
    const sentences = speechText(text, this.deps.lang)
      .split(/(?<=[.!?:;])\s+/)
      .map((s) => s.trim())
      .filter(Boolean);
    const ready = finished ? sentences.length : Math.max(0, sentences.length - 1);
    for (; this.said < ready; this.said++) this.queue.push({ text: sentences[this.said]! });
    if (finished) this.answerDone = true;
    this.pump();
  }

  /** The next sentence, the one after it made meanwhile; Arc listens again once the answer is read. */
  private pump() {
    if (this.playing || this.ended() || this.phase === "hearing" || this.phase === "transcribing") return;
    const piece = this.queue.shift();
    if (!piece) {
      if (this.answerDone && (this.phase === "thinking" || this.phase === "speaking")) this.set("listening");
      return;
    }
    const round = this.round;
    piece.audio ??= this.deps.speak(piece.text);
    const next = this.queue[0];
    if (next) next.audio ??= this.deps.speak(next.text);
    this.playing = { done: Promise.resolve(), stop: () => {}, level: () => 0 };
    piece.audio
      .then((audio) => {
        if (round !== this.round || this.ended()) return;
        const playback = this.deps.play(audio);
        this.playing = playback;
        this.set("speaking");
        return playback.done;
      })
      .then(
        () => {
          if (round !== this.round) return;
          this.playing = null;
          this.pump();
        },
        (e) => {
          if (round !== this.round || this.ended()) return;
          // The voice refused: the answer stays written in the chat, and Arc listens.
          this.deps.onError(e, "speak");
          this.playing = null;
          this.queue = [];
          this.answerDone = true;
          this.set("listening");
        },
      );
  }

  /** Arc stops speaking and listens (the person spoke over it, or pressed the orb); the answer goes on in the chat. */
  interrupt() {
    if (this.phase !== "speaking" && this.phase !== "thinking") return;
    this.round++;
    this.playing?.stop();
    this.playing = null;
    this.queue = [];
    this.answerDone = true;
    this.over = 0;
    this.set("listening");
    this.tick();
  }

  end(why = "call_closed") {
    if (this.ended()) return;
    this.round++;
    if (this.timer) clearInterval(this.timer);
    this.playing?.stop();
    this.playing = null;
    this.queue = [];
    void this.recording?.stop().catch(() => undefined);
    this.recording = null;
    this.mic?.stop(why);
    this.set("ended");
  }
}

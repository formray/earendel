import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { AudioLines, PhoneOff } from "lucide-react";
import type { Conversation } from "@/contract";
import { useT } from "@/i18n/i18n";
import { usePref } from "@/settings/prefs";
import { useStore } from "@/state/store";
import type { Phase, VoiceCall } from "@/voice/call";
import { makeOrb, type OrbState } from "@/voice/orb";
import { endCall, startCall, useCall } from "@/voice/session";
import { voiceSides } from "@/voice/voice";
import { Tip } from "./common";

/**
 * Voice mode (inventory 6.1): the composer's button opens a call where the app can both listen and speak
 * (`GET /system` → voice) and Settings › Voice › Dictation is on.
 */
export function CallButton({ conversation }: { conversation: Conversation | null }) {
  const t = useT();
  const dictation = useStore((s) => voiceSides(s.system).dictation);
  const speech = useStore((s) => voiceSides(s.system).speech);
  const on = usePref("EarendelVoiceDictation");
  const busy = useCall((s) => !!s.call);
  if (!dictation || !speech || !on) return null;
  return (
    <Tip text={t("Voice mode")}>
      <button
        type="button"
        aria-label={t("Voice mode")}
        disabled={busy}
        onClick={() => startCall(conversation)}
        className="inline-flex h-8 w-8 items-center justify-center rounded-lg text-muted hover:bg-panel hover:text-ink disabled:opacity-40"
      >
        <AudioLines size={16} />
      </button>
    </Tip>
  );
}

const ORB: Record<Phase, OrbState> = {
  starting: "idle",
  listening: "listening",
  hearing: "listening",
  transcribing: "thinking",
  thinking: "thinking",
  speaking: "speaking",
  ended: "idle",
};

const SAYS: Record<Phase, string> = {
  starting: "Opening the microphone…",
  listening: "Listening…",
  hearing: "Listening…",
  transcribing: "Writing down what you said…",
  thinking: "Thinking…",
  speaking: "Speaking. Press the ring to stop.",
  ended: "",
};

/**
 * The call in place of the composer, as Open WebUI's call took the input's place today: the orb, what Arc is
 * doing in words, and End call. Pressing the orb while Arc speaks stops its voice and Arc listens.
 */
export function CallPanel() {
  const t = useT();
  const call = useCall((s) => s.call);
  if (!call) return null;
  return <Live call={call} t={t} />;
}

function Live({ call, t }: { call: VoiceCall; t: ReturnType<typeof useT> }) {
  const phase = useSyncExternalStore(
    (f) => call.subscribe(f),
    () => call.phase,
  );
  const dead = useDead(call);
  const speaking = phase === "speaking";
  const end = useRef<HTMLButtonElement>(null);
  // The keyboard's place moves to End call, since the message box it was in is gone.
  useEffect(() => end.current?.focus(), []);
  useEffect(() => {
    const keys = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && endCall();
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, []);
  const note = dead ? t("The microphone sends no sound: choose the right input in System Settings › Sound.") : "";
  return (
    <section aria-label={t("Voice mode")} className="flex flex-col items-center gap-2 rounded-2xl border border-line bg-raised px-4 pt-3 pb-3 shadow-sm">
      <button
        type="button"
        onClick={() => call.interrupt()}
        disabled={!speaking && phase !== "thinking"}
        aria-label={speaking ? t("Stop Arc speaking") : t(SAYS[phase])}
        className="rounded-full disabled:cursor-default"
      >
        <OrbCanvas call={call} phase={phase} />
      </button>
      <p role="status" aria-live="polite" className="min-h-5 text-[13.5px] text-muted">
        {t(SAYS[phase])}
      </p>
      {note && <p className="max-w-md text-center text-[12.5px] text-amber-700 dark:text-amber-300">{note}</p>}
      <button
        ref={end}
        type="button"
        onClick={() => endCall()}
        className="mt-1 inline-flex h-9 items-center gap-2 rounded-full bg-red-500/12 px-4 text-[13px] font-medium text-red-600 hover:bg-red-500/20 dark:text-red-400"
      >
        <PhoneOff size={15} />
        {t("End call")}
      </button>
    </section>
  );
}

/** Whether the microphone gives nothing, read with the orb's levels (not a phase). */
function useDead(call: VoiceCall) {
  const [dead, setDead] = useState(false);
  useEffect(() => {
    const timer = setInterval(() => setDead(call.levels().dead), 500);
    return () => clearInterval(timer);
  }, [call]);
  return dead;
}

function OrbCanvas({ call, phase }: { call: VoiceCall; phase: Phase }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const reduce = usePref("EarendelReduceMotion");
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const still = reduce || !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    let orb: ReturnType<typeof makeOrb> = null;
    try {
      orb = makeOrb(el, still);
    } catch {
      orb = null;
    }
    if (!orb) return;
    let frame = 0;
    const loop = (stamp: number) => {
      if (!document.hidden) {
        const { mic, out } = call.levels();
        orb.step(ORB[call.phase], mic, out, stamp, document.documentElement.dataset.theme !== "dark");
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, [call, reduce]);
  return <canvas ref={canvas} aria-hidden="true" className="block h-36 w-36" data-orb={ORB[phase]} />;
}

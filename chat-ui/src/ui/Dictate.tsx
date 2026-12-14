import { useEffect, useState } from "react";
import { Loader2, Mic, Square } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { usePref } from "@/settings/prefs";
import { toast, useStore } from "@/state/store";
import { useDictation } from "@/voice/dictation";
import { voiceError, voiceSides } from "@/voice/voice";
import { cx, Tip } from "./common";

/**
 * The composer's microphone (inventory 2.14): shown where the app has dictation (`GET /system` → voice) and
 * Settings › Voice › Dictation is on. Press to speak, press again to put the words in the message; a limit
 * from Settings › Voice stops it by itself.
 */
export function Dictate({ onWords }: { onWords: (words: string) => void }) {
  const t = useT();
  const dictation = useStore((s) => voiceSides(s.system).dictation);
  const on = usePref("EarendelVoiceDictation");
  const maxSeconds = usePref("EarendelVoiceMaxSeconds");
  const d = useDictation({ maxSeconds, onText: onWords, onError: (e) => toast(voiceError(e, "listen", t)) });
  const seconds = useSeconds(d.state.phase === "recording" ? d.state.since : null);
  if (!dictation || !on) return null;
  const recording = d.state.phase === "recording";
  const busy = d.state.phase === "transcribing";
  const label = recording ? t("Stop dictating") : busy ? t("Writing down what you said…") : t("Dictate");
  return (
    <Tip text={label}>
      <button
        type="button"
        aria-label={label}
        aria-pressed={recording}
        disabled={busy}
        onClick={d.toggle}
        className={cx(
          "inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[12.5px] tabular-nums",
          recording ? "bg-red-500/12 text-red-600 dark:text-red-400" : "text-muted hover:bg-panel hover:text-ink",
        )}
      >
        {busy ? <Loader2 size={15} className="arc-spin" /> : recording ? <Square size={11} fill="currentColor" /> : <Mic size={15} />}
        {recording && clock(seconds)}
      </button>
    </Tip>
  );
}

const clock = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;

function useSeconds(since: number | null): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (since == null) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [since]);
  return since == null ? 0 : Math.max(0, Math.floor((now - since) / 1000));
}

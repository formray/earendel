import { useEffect, useRef, useState } from "react";
import { ApiError } from "@/api/client";
import { msg } from "@/i18n/i18n";
import { api, errorText } from "@/state/store";
import { playWav } from "./playWav";

// Settings › Voice › Reading aloud, «Listen» (VoicePreview.swift): one sentence in the chosen voice through
// v1 `POST /voice/speak` (1.14.0), the route the chat's Read Aloud uses; it works with read-aloud on or off.

/** The sample in the voice's own language (engine tts.rs: Heart and Michael English, Sara and Nicola Italian). */
export const sampleSentence = (voice: string) =>
  ["af_heart", "am_michael"].includes(voice) ? "Hi, I'm Arc. This is how I read your answers." : "Ciao, sono Arc. Così leggo le tue risposte."; // i18n: keep, the voice's language

export type Preview = { state: "idle" | "loading" | "playing"; problem: string | null; toggle: (voice: string) => void };

/** One sample at a time: a second press stops it; an answer to an older press changes nothing. */
export function useVoicePreview(): Preview {
  const [state, setState] = useState<Preview["state"]>("idle");
  const [problem, setProblem] = useState<string | null>(null);
  const turn = useRef(0);
  const stopPlaying = useRef<(() => void) | null>(null);
  const stop = () => {
    turn.current += 1;
    stopPlaying.current?.();
    stopPlaying.current = null;
    setState("idle");
  };
  useEffect(() => stop, []);
  const toggle = (voice: string) => {
    if (state !== "idle") return stop();
    stop();
    const mine = turn.current;
    setProblem(null);
    setState("loading");
    api()
      .speak({ text: sampleSentence(voice), voice, speed: 1 })
      .then((wav) => {
        if (turn.current !== mine) return;
        setState("playing");
        stopPlaying.current = playWav(wav, () => turn.current === mine && stop());
      })
      .catch((e: unknown) => {
        if (turn.current !== mine) return;
        setState("idle");
        setProblem(e instanceof ApiError ? errorText(e) : msg("The voice engine is not answering: try again shortly."));
      });
  };
  return { state, problem, toggle };
}

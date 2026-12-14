import { ApiError } from "@/api/client";
import type { SystemInfo, VoiceAvailability } from "@/contract";

/**
 * The microphone and the call show only where dictation is; Read Aloud uses Earendel's voice only where
 * speech is. A host before 1.26.0 says nothing: no dictation, and Read Aloud as before (its own 503 falls back).
 */
export function voiceSides(system: SystemInfo | null | undefined): VoiceAvailability & { known: boolean } {
  // `voice` is always sent since 1.26.0; an older host's /system has none, whatever the type says.
  const v = system?.voice as VoiceAvailability | undefined;
  return { dictation: !!v?.dictation, speech: v ? !!v.speech : true, known: !!v };
}

type Say = (text: string) => string;

/**
 * A refused dictation or reading in words, never a status (today's loader.js, prova guidata 2026-11-27): the
 * host's own sentence when it gives one (the engine's «still downloading (40%)»), else what today says.
 */
export function voiceError(e: unknown, side: "listen" | "speak", t: Say): string {
  if (e instanceof ApiError && (e.code === "voice_unavailable" || e.code === "voice_failed") && e.message) return e.message;
  if (e instanceof DOMException && (e.name === "NotAllowedError" || e.name === "SecurityError"))
    return t("Earendel may not use the microphone. Allow it in System Settings › Privacy & Security › Microphone.");
  if (e instanceof DOMException && e.name === "NotFoundError") return t("No microphone is connected to this Mac.");
  return side === "listen"
    ? t("Arc can't listen right now: dictation didn't start, usually because the Mac's memory is full. Try again shortly, or type the message.")
    : t("Arc can't speak right now: the voice didn't start, usually because the Mac's memory is full. The answer stays written in the chat.");
}

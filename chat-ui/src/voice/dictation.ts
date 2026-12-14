import { useEffect, useRef, useState } from "react";
import { api } from "@/state/store";

export type DictationState = { phase: "idle" } | { phase: "recording"; since: number } | { phase: "transcribing" };

/**
 * One dictation in the composer (inventory 2.14, today's microphone): the recording as WebKit makes it goes to
 * `POST /voice/transcribe` (1.26.0) and its words come back. It stops when the person presses again, or by
 * itself after `maxSeconds` (Settings › Voice; 0 is no limit, as today's VoiceSettings.maxSeconds). The
 * microphone's tracks always stop: after the recording, on an error, and when the composer goes.
 */
export function useDictation({ maxSeconds, onText, onError }: { maxSeconds: number; onText: (text: string) => void; onError: (e: unknown) => void }) {
  const [state, setState] = useState<DictationState>({ phase: "idle" });
  const live = useRef<{ recorder: MediaRecorder; stream: MediaStream; timer: ReturnType<typeof setTimeout> | null } | null>(null);
  const handlers = useRef({ onText, onError });
  useEffect(() => {
    handlers.current = { onText, onError };
  });

  const release = () => {
    const l = live.current;
    live.current = null;
    if (!l) return;
    if (l.timer) clearTimeout(l.timer);
    l.stream.getTracks().forEach((t) => t.stop());
  };
  useEffect(() => () => {
    const l = live.current;
    if (l) {
      l.recorder.ondataavailable = l.recorder.onstop = null;
      if (l.recorder.state !== "inactive") l.recorder.stop();
    }
    release();
  }, []);

  const stop = () => {
    const l = live.current;
    if (l && l.recorder.state !== "inactive") l.recorder.stop();
  };

  const start = async () => {
    if (live.current) return;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    } catch (e) {
      handlers.current.onError(e);
      return;
    }
    const recorder = new MediaRecorder(stream);
    const parts: Blob[] = [];
    recorder.ondataavailable = (e) => e.data.size && parts.push(e.data);
    recorder.onstop = async () => {
      release();
      const audio = new Blob(parts, { type: recorder.mimeType || parts[0]?.type || "" });
      if (!audio.size) return setState({ phase: "idle" });
      setState({ phase: "transcribing" });
      try {
        const { text } = await api().transcribe(audio);
        if (text.trim()) handlers.current.onText(text.trim());
      } catch (e) {
        handlers.current.onError(e);
      } finally {
        setState({ phase: "idle" });
      }
    };
    const timer = maxSeconds > 0 ? setTimeout(stop, maxSeconds * 1000) : null;
    live.current = { recorder, stream, timer };
    recorder.start(250);
    setState({ phase: "recording", since: Date.now() });
  };

  return { state, start, stop, toggle: () => (state.phase === "recording" ? stop() : state.phase === "idle" ? void start() : undefined) };
}

/** The dictated words into the composer's text at the caret: a space between them and what is there. */
export function insertDictated(text: string, words: string, caret: number | null): { text: string; caret: number } {
  const at = caret == null ? text.length : Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, at);
  const after = text.slice(at);
  const lead = before && !/\s$/.test(before) ? " " : "";
  const tail = after && !/^\s/.test(after) ? " " : "";
  const next = before + lead + words + tail + after;
  return { text: next, caret: (before + lead + words).length };
}

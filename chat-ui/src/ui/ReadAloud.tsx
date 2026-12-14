import { useEffect, useRef, useState } from "react";
import { Square, Volume2 } from "lucide-react";
import { ApiError } from "@/api/client";
import { useLang, useT } from "@/i18n/i18n";
import { speechChunks, speechText } from "@/state/speech";
import { api, errorText, toast, useStore } from "@/state/store";
import { supports } from "@/state/supports";
import { voiceSides } from "@/voice/voice";
import { IconButton } from "./common";

/** The reading under way, whichever answer started it: a new one stops it. */
let stopCurrent: (() => void) | null = null;

/**
 * Read Aloud (inventory 3.10): Earendel's own voice (`POST /voice/speak`, 1.14.0), a few sentences at a
 * time with the next piece made while one plays. Without a voice in the app (503 `voice_unavailable`)
 * or with an older host, the Mac's voices read it as before.
 */
export function ReadAloud({ text }: { text: string }) {
  const t = useT();
  const lang = useLang();
  // Earendel's voice where the app ships it (1.26.0 says so; before, its own 503 falls back), else the Mac's.
  const host = useStore((s) => supports(s.system?.protocol, "speak") && voiceSides(s.system).speech);
  const [speaking, setSpeaking] = useState(false);
  const mine = useRef<(() => void) | null>(null);
  // Leaving the chat stops this answer's reading, never another one's.
  useEffect(() => () => void (stopCurrent && stopCurrent === mine.current && stopCurrent()), []);
  if (!text.trim() || (!host && typeof speechSynthesis === "undefined")) return null;

  const toggle = () => {
    const wasMine = speaking;
    stopCurrent?.();
    if (wasMine) return;
    const words = speechText(text, lang);
    const done = () => {
      setSpeaking(false);
      if (stopCurrent === mine.current) stopCurrent = null;
    };
    setSpeaking(true);
    mine.current = stopCurrent = host ? readWithHost(words, lang, done) : readWithMac(words, lang, done);
  };
  return (
    <IconButton label={speaking ? t("Stop reading") : t("Read aloud")} onClick={toggle}>
      {speaking ? <Square size={13} /> : <Volume2 size={14} />}
    </IconButton>
  );
}

function readWithMac(words: string, lang: string, done: () => void): () => void {
  if (typeof speechSynthesis === "undefined") {
    done();
    return () => {};
  }
  speechSynthesis.cancel();
  const u = new SpeechSynthesisUtterance(words);
  u.lang = lang === "it" ? "it-IT" : "en-US";
  u.onend = u.onerror = done;
  speechSynthesis.speak(u);
  return () => {
    u.onend = u.onerror = null;
    speechSynthesis.cancel();
    done();
  };
}

function readWithHost(words: string, lang: string, done: () => void): () => void {
  const pieces = speechChunks(words);
  let stopped = false;
  let audio: HTMLAudioElement | null = null;
  let fallback: (() => void) | null = null;
  const make = (i: number) => (i < pieces.length ? api().speak({ text: pieces[i]! }) : null);
  const play = (blob: Blob) =>
    new Promise<void>((resolve, reject) => {
      const url = URL.createObjectURL(blob);
      audio = new Audio(url);
      const end = () => {
        URL.revokeObjectURL(url);
        resolve();
      };
      audio.onended = end;
      audio.onpause = end;
      audio.onerror = () => {
        URL.revokeObjectURL(url);
        reject(new Error("audio"));
      };
      audio.play().catch(reject);
    });

  void (async () => {
    try {
      let next = make(0);
      for (let i = 0; next && !stopped; i++) {
        const blob = await next;
        next = make(i + 1);
        if (stopped) break;
        await play(blob);
      }
    } catch (e) {
      if (stopped) return;
      if (e instanceof ApiError && e.code === "voice_unavailable") {
        fallback = readWithMac(words, lang, done);
        return;
      }
      toast(errorText(e));
    }
    if (!fallback) done();
  })();

  return () => {
    stopped = true;
    (audio as HTMLAudioElement | null)?.pause();
    fallback?.();
    done();
  };
}

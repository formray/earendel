import { create } from "zustand";
import type { Conversation, Message } from "@/contract";
import { appLang, translate } from "@/i18n/i18n";
import { currentPage } from "@/pages/route";
import { useDraftChoice } from "@/state/choice";
import { chipsOf, draftKey, webChoice } from "@/state/drafts";
import { currentRoute } from "@/state/route";
import { api, errorText, toast, useStore } from "@/state/store";
import { submit } from "@/state/submit";
import { FLUSH_DRAFT_EVENT } from "@/state/temporary";
import { VoiceCall, type Playback, type Recording } from "./call";
import { openMic } from "./mic";
import { voiceError } from "./voice";

/**
 * The call in this window: one at a time, kept outside the composer so it lives on when a new chat is
 * saved under its id by its first question (today's defect 13). It ends when the person ends it, opens
 * another chat, or the page goes; the microphone always closes with it (H-030).
 */
type CallSession = { call: VoiceCall | null; conversationId: string | null; sending: boolean; answer: string | null };
export const useCall = create<CallSession>(() => ({ call: null, conversationId: null, sending: false, answer: null }));

const log = (line: Parameters<ReturnType<typeof api>["voiceLog"]>[0]) => void api().voiceLog(line).catch(() => undefined);
const say = (text: string) => translate(appLang(), text);

const textOf = (m: Message) => m.parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n\n");
const over = (m: Message) => m.status !== "running" && m.status !== "queued";

export function startCall(conversation: Conversation | null) {
  if (useCall.getState().call) return;
  const call = new VoiceCall({
    openMic: () =>
      openMic({
        log,
        onEnded: () => {
          if (useCall.getState().call !== call) return;
          toast(say("The microphone was closed, so the call ended. Open Voice mode again to talk."));
          endCall("ended");
        },
      }),
    record,
    transcribe: (audio) => api().transcribe(audio).then((r) => r.text),
    send: async (text) => {
      const session = useCall.getState();
      if (session.call !== call) return;
      const chat = chatOf(session.conversationId, conversation);
      // The composer's last Web toggle may still be waiting for its debounced draft save.
      window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT));
      const key = draftKey(session.conversationId, useDraftChoice.getState().project);
      const { web: webSearch, webManual } = webChoice(chipsOf(key), useStore.getState().settings?.web_search_default ?? true);
      // The last answer is over for the call: until this one's id is known, nothing is read.
      useCall.setState({ sending: true, answer: null });
      try {
        const { conversationId, sent } = await submit(chat, { text, webSearch, webManual });
        // The reply may arrive after another call has opened, even in the same chat.
        if (useCall.getState().call !== call) return;
        useCall.setState({ conversationId, answer: sent.assistant.id });
        follow();
      } finally {
        if (useCall.getState().call === call) useCall.setState({ sending: false });
      }
    },
    speak: (text) => api().speak({ text }),
    play,
    interruption: () => useStore.getState().settings?.voice?.interruption ?? true,
    lang: appLang(),
    onError: (e, side) => toast(side === "send" ? errorText(e) : voiceError(e, side, say)),
  });
  useCall.setState({ call, conversationId: conversation?.id ?? null, sending: false, answer: null });
  call.subscribe(() => call.phase === "ended" && useCall.getState().call === call && useCall.setState({ call: null, answer: null }));
  void call.start();
}

export function endCall(why = "call_closed") {
  useCall.getState().call?.end(why);
  useCall.setState({ call: null, answer: null, sending: false });
}

/** The chat the call's words go to: the one it is in (listed, or open on screen), else the one it began in. */
function chatOf(id: string | null, began: Conversation | null): Conversation | null {
  if (!id) return began;
  const s = useStore.getState();
  return s.app.conversations[id] ?? (s.conv?.conversation.id === id ? s.conv.conversation : null) ?? began;
}

/** The answer, as it streams, reaches the call (also an answer already over before its id was known). */
function follow() {
  const { call, answer } = useCall.getState();
  if (!call || !answer) return;
  const m = useStore.getState().conv?.messages[answer];
  if (m) call.feed(textOf(m), over(m));
}
useStore.subscribe(follow);

// Another chat, or a page that goes: the call ends. A new chat saved under its id by the call's own
// question is the same chat.
if (typeof window !== "undefined") {
  // Two unsaved chats can have exactly the same URL. A first send clears its project
  // immediately before navigating to the saved chat, so check the address after that turn.
  useDraftChoice.subscribe((next, prev) => {
    const { call, conversationId } = useCall.getState();
    if (!call || conversationId !== null || next.project === prev.project) return;
    queueMicrotask(() => {
      if (useCall.getState().call === call && !currentRoute()) endCall("navigation");
    });
  });
  window.addEventListener("hashchange", () => {
    const { call, conversationId } = useCall.getState();
    if (!call) return;
    // submit resolves with its own chat id before the browser delivers hashchange.
    // A different route, even while sending, belongs to another chat or page.
    if (currentPage() || currentRoute() !== conversationId) endCall("navigation");
  });
  window.addEventListener("pagehide", () => endCall("pagehide"));
}

/** What the person says, recorded from the gated microphone as WebKit records it. */
function record(stream: MediaStream): Recording {
  const recorder = new MediaRecorder(stream);
  const parts: Blob[] = [];
  recorder.ondataavailable = (e) => e.data.size && parts.push(e.data);
  recorder.start(250);
  return {
    stop: () =>
      new Promise<Blob>((resolve) => {
        recorder.onstop = () => resolve(new Blob(parts, { type: recorder.mimeType || parts[0]?.type || "" }));
        if (recorder.state === "inactive") recorder.onstop(new Event("stop"));
        else recorder.stop();
      }),
  };
}

/*
 * Arc's voice: each sentence's WAV played in an audio element. Its sound is never routed through Web Audio
 * (WebKit's media-element source gave zeros, which would silence Arc): the same audio is decoded once into a
 * loudness envelope, 20 values a second, read at the element's time, for the orb (today's loader.js). Each
 * step goes to voice.log (play, playing, ended, an error's code, a refused play()), as today.
 */
const RATE = 20;
let decoder: AudioContext | null = null;

export function envelopeOf(data: Float32Array, sampleRate: number): Float32Array {
  const step = Math.max(1, Math.round(sampleRate / RATE));
  const out = new Float32Array(Math.ceil(data.length / step));
  for (let i = 0; i < out.length; i++) {
    let sum = 0;
    let n = 0;
    for (let j = i * step; j < Math.min(data.length, (i + 1) * step); j++) {
      sum += data[j]! * data[j]!;
      n++;
    }
    out[i] = n ? Math.sqrt(sum / n) : 0;
  }
  return out;
}

function play(audio: Blob): Playback {
  const url = URL.createObjectURL(audio);
  const element = new Audio(url);
  let envelope: Float32Array | null = null;
  const out = (what: string, extra: Record<string, string | number | boolean> = {}) =>
    log({ event: "out", what, volume: element.volume, muted: element.muted, paused: element.paused, ready: element.readyState, ...extra });
  void audio
    .arrayBuffer()
    .then((bytes) => (decoder ??= new AudioContext()).decodeAudioData(bytes))
    .then((decoded) => void (envelope = envelopeOf(decoded.getChannelData(0), decoded.sampleRate)))
    .catch(() => undefined);
  let stop = () => {};
  const done = new Promise<void>((resolve, reject) => {
    const finish = () => {
      URL.revokeObjectURL(url);
      resolve();
    };
    element.onplaying = () => out("playing");
    element.onended = () => {
      out("ended");
      finish();
    };
    element.onerror = () => {
      out("error", { code: element.error?.code ?? 0 });
      URL.revokeObjectURL(url);
      reject(new Error("audio"));
    };
    stop = () => {
      element.onended = element.onerror = null;
      element.pause();
      finish();
    };
    out("play");
    element.play().catch((e: unknown) => {
      out("rejected", { name: String((e as { name?: string })?.name ?? "") });
      reject(e);
    });
  });
  return { done, stop: () => stop(), level: () => (envelope && !element.paused ? (envelope[Math.floor(element.currentTime * RATE)] ?? 0) : 0) };
}

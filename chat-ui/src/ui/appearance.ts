import { useSyncExternalStore } from "react";
import { usePref } from "@/settings/prefs";
import { useStore } from "@/state/store";

/**
 * Settings › Appearance › Chat, read by the conversation as today's app applies it (AppearanceSettings.swift
 * `chatCSS`, loader.js «Transcript view», «Tool calls» and the diff cards, composer.js `earendelComposerLayout`).
 * Display only: nothing the host stores or sends changes.
 */

/** Message width: Open WebUI's column is 58rem, 44rem narrow, the whole pane full (`ChatWidth.css`). */
export const CHAT_WIDTH = { narrow: "44rem", medium: "58rem", full: "100%" } as const;

export function useChatWidth(): string {
  const w = usePref("EarendelChatWidth");
  return CHAT_WIDTH[w as keyof typeof CHAT_WIDTH] ?? CHAT_WIDTH.medium;
}

export const LEVELS = ["normal", "reasoning", "detailed"] as const;
export type Level = (typeof LEVELS)[number];
/** The names Settings › Appearance gives them. */
export const LEVEL_NAME: Record<Level, string> = { normal: "Normal", reasoning: "Reasoning", detailed: "Detailed" };
const isLevel = (v: unknown): v is Level => typeof v === "string" && (LEVELS as readonly string[]).includes(v);

/** A chat's own transcript view (today's «…» menu of the chat's header), kept on this Mac per chat. */
const KEY = "earendel-transcript:";
const memory = new Map<string, Level>();
const listeners = new Set<() => void>();

export function chatLevel(id: string): Level | null {
  try {
    const v = localStorage.getItem(KEY + id);
    if (isLevel(v)) return v;
  } catch {
    /* storage refused: the copy in memory */
  }
  return memory.get(id) ?? null;
}

/** `null` goes back to the Appearance default. */
export function setChatLevel(id: string, level: Level | null) {
  if (level) memory.set(id, level);
  else memory.delete(id);
  try {
    if (level) localStorage.setItem(KEY + id, level);
    else localStorage.removeItem(KEY + id);
  } catch {
    /* kept in memory */
  }
  listeners.forEach((f) => f());
}

function subscribe(f: () => void) {
  listeners.add(f);
  const storage = (e: StorageEvent) => e.key?.startsWith(KEY) && f();
  window.addEventListener("storage", storage);
  return () => {
    listeners.delete(f);
    window.removeEventListener("storage", storage);
  };
}

/** The chat's own level, or `null` when it follows Appearance. */
export function useChatLevel(id: string | null | undefined): Level | null {
  return useSyncExternalStore(subscribe, () => (id ? chatLevel(id) : null));
}

/** A chat's transcript view: its own choice, else Appearance's. */
export function useLevel(id: string | null | undefined): Level {
  const own = useChatLevel(id);
  const standard = usePref("EarendelTranscriptView");
  return own ?? (isLevel(standard) ? standard : "reasoning");
}

/**
 * How the shown chat's story reads:
 * - `level`: Normal and Reasoning show the reasoning as one closed «Thought for N s» line, as 0.5's app did
 *   beside its panels (rc.5 3.14), Detailed opens it; the chat's own choice wins over Appearance's.
 * - `reasoningOpen`: reasoning and Arc's steps open by themselves (Show reasoning open, or Detailed).
 * - `stepsOpen`: Arc's steps open by themselves (Show reasoning open only: at every level a step starts
 *   closed otherwise, founder 2026-11-29).
 * - `toolDetail`: the data a tool got and gave (Technical, or Product in Detailed).
 * - `technical`: tools named as they are (`read_file`), not in words.
 */
export function useTranscript() {
  const level = useLevel(useStore((s) => s.conv?.conversation.id ?? null));
  const open = usePref("EarendelReasoningOpen");
  const tools = useStore((s) => s.settings?.tool_calls ?? "technical");
  const technical = tools !== "simple";
  return {
    level,
    reasoningOpen: open || level === "detailed",
    stepsOpen: open || tools === "transcript",
    toolDetail: technical || level === "detailed",
    technical,
  };
}

export type DiffView = "open" | "closed" | "hidden";

/** File diffs: open (the default), closed on the file's name, or hidden (only «Changed N files»). */
export function useDiffView(): DiffView {
  const v = usePref("EarendelDiffView");
  return v === "closed" || v === "hidden" ? v : "open";
}

/** Where the project selector sits: below the box (Claude) or above it (Codex). */
export function useComposerStyle(): "claude" | "codex" {
  return usePref("EarendelComposerStyle") === "codex" ? "codex" : "claude";
}

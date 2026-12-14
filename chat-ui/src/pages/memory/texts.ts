import { ApiError } from "@/api/client";
import { translate, type Lang } from "@/i18n/i18n";
import type { LearnedItem, LearnedSkill, MemoryEntry } from "./api";

/**
 * The host's reason as a sentence (MemoryPage.swift `memoryErrorText`). `loading`: the whole memory was
 * asked for, so a 404 is a host without the memory, never an entry that went away.
 */
export function memoryError(lang: Lang, e: unknown, entryLimit = 300, loading = false): string {
  const t = (s: string, vars?: Record<string, string | number>) => translate(lang, s, vars);
  if (!(e instanceof ApiError)) return t("Earendel is not answering. Try again in a few seconds.");
  if (e.status === 403) return t("Earendel refused the request. Reload the window and try again.");
  if (loading && e.status === 404) return t("This version of Earendel does not have the memory yet.");
  switch (e.code) {
    case "empty":
    case "text_required":
      return t("Write something before saving.");
    case "too_long":
      return t("An entry can be at most {n} characters.", { n: entryLimit });
    case "full":
      return t("The memory is full: remove or shorten an entry before adding more.");
    case "too_many_pending":
      return t("There are already 10 proposals: confirm or delete the ones you have.");
    case "not_found":
      return t("This entry is no longer there.");
    case "unreadable":
      return t("The memory file is damaged and is left untouched. Export the diagnostics from the Earendel menu.");
  }
  if (e.status === 404) return t("This version of Earendel does not have the memory yet.");
  if (e.status >= 500) return t("The memory could not be saved. Try again.");
  return t("Earendel is not answering. Try again in a few seconds.");
}

const SOURCES: Record<string, string> = { chat: "From the chat", page: "Written here", proposal: "Proposed by Arc" };

/** «From the chat · 30 Oct». `added_at` is in seconds. */
export function entryOrigin(lang: Lang, e: MemoryEntry): string {
  const origin = SOURCES[e.source] ? translate(lang, SOURCES[e.source]!) : "";
  const day = e.added_at ? new Intl.DateTimeFormat(lang === "it" ? "it-IT" : "en-GB", { day: "numeric", month: "short" }).format(new Date(e.added_at * 1000)) : "";
  return [origin, day].filter(Boolean).join(" · ");
}

/** «Lesson from a correction · html · job 1764…». */
export function learnedOrigin(lang: Lang, item: LearnedItem): string {
  const what = translate(lang, item.type === "lesson" ? "Lesson from a correction" : "Recipe from a confirmed delivery");
  return [what, item.kind, item.source_job ? translate(lang, "job {id}", { id: item.source_job }) : ""].filter(Boolean).join(" · ");
}

/** «Learned 10 Dec · job job_7»; a guide from a document names it. `created` is `YYYY-MM-DD`. */
export function skillOrigin(lang: Lang, skill: LearnedSkill): string {
  const at = /^\d{4}-\d{2}-\d{2}$/.test(skill.created) ? new Date(skill.created + "T12:00:00") : null;
  const day = at ? new Intl.DateTimeFormat(lang === "it" ? "it-IT" : "en-GB", { day: "numeric", month: "short" }).format(at) : "";
  const learned = day ? translate(lang, "Learned {date}", { date: day }) : "";
  const from = skill.job ? translate(lang, "job {id}", { id: skill.job }) : skill.source ? translate(lang, "from {source}", { source: skill.source }) : "";
  return [learned, from].filter(Boolean).join(" · ");
}

/** A quoted excerpt for a question: at most 160 characters. */
export const excerpt = (text: string) => (text.length > 160 ? text.slice(0, 160) + "…" : text);

export const MEMORY_DATA_STRINGS = [...Object.values(SOURCES), "Lesson from a correction", "Recipe from a confirmed delivery", "job {id}", "Learned {date}", "from {source}"];

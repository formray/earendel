import { translate, type Lang } from "@/i18n/i18n";
import type { Artifact, ArtifactKind } from "./api";

export type Filter = "all" | ArtifactKind;

/** The page's tabs, in order. */
export const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "All|artifacts" },
  { id: "program", label: "Programs" },
  { id: "file", label: "Files" },
  { id: "image", label: "Images" },
  { id: "document", label: "Documents" },
  { id: "web", label: "Web pages" },
];

export const KIND_NAMES: Record<ArtifactKind, string> = { program: "Program", file: "File", image: "Image", document: "Document", web: "Web page" };

export const kindName = (lang: Lang, kind: string) => translate(lang, KIND_NAMES[kind as ArtifactKind] ?? "File");

/** Every word of the search must appear in the name, path, project, chat title or kind (both languages' kind words match). */
export function filterArtifacts(rows: Artifact[], filter: Filter, query: string, lang: Lang): Artifact[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter((r) => {
    if (filter !== "all" && r.kind !== filter) return false;
    const hay = [r.name, r.relative, r.project, r.chat_title ?? "", kindName(lang, r.kind)].join(" ").toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export function counts(rows: Artifact[], query: string, lang: Lang): Record<Filter, number> {
  return Object.fromEntries(FILTERS.map((f) => [f.id, filterArtifacts(rows, f.id, query, lang).length])) as Record<Filter, number>;
}

/** «547 bytes», «3.8 KB», «12 MB»: decimal units, as the Finder. */
export function size(lang: Lang, bytes: number): string {
  if (bytes < 1000) return translate(lang, bytes === 1 ? "1 byte" : "{n} bytes", { n: bytes });
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const text = new Intl.NumberFormat(lang === "it" ? "it-IT" : "en-GB", { maximumFractionDigits: value < 10 ? 1 : 0 }).format(value);
  return `${text} ${units[unit]}`;
}

/** «Today, 09:57», «Yesterday, 14:02», «28 Oct 2026». */
export function day(lang: Lang, seconds: number, now = new Date()): string {
  const d = new Date(seconds * 1000);
  const locale = lang === "it" ? "it-IT" : "en-GB";
  const time = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }).format(d);
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (d.toDateString() === now.toDateString()) return translate(lang, "Today, {time}", { time });
  if (d.toDateString() === yesterday.toDateString()) return translate(lang, "Yesterday, {time}", { time });
  return new Intl.DateTimeFormat(locale, { day: "numeric", month: "short", year: "numeric" }).format(d);
}

/** The host's label, or the native default for its verdict. */
export const verificationLabel = (lang: Lang, r: Artifact) => r.verification?.label || translate(lang, r.verification?.verified ? "Verified" : "With reservations");

/** The page's sentence for a refused Desktop copy (ArtifactsPage.swift `desktopFailure`). */
export function desktopFailure(lang: Lang, reason: string | undefined, name: string): string {
  const t = (s: string) => translate(lang, s, { name });
  switch (reason) {
    case "not_found":
      return t("{name} is no longer where Arc delivered it.");
    case "unsafe_bundle":
      return t("{name} contains links to files outside it: for safety it is not copied.");
    case "too_large":
      return t("{name} is too large for a copy on the Desktop.");
    case "name_unavailable":
      return t("There are already too many copies of {name} on the Desktop.");
    case "desktop_unavailable":
      return t("The Desktop cannot be reached.");
    default:
      return t("{name} could not be copied to the Desktop.");
  }
}

/** The host's live preview address, opened only when it is a private http port on 127.0.0.1 other than the host's own. */
export function liveAddress(link: string, hostPort: string): string | null {
  if (!URL.canParse(link)) return null;
  const url = new URL(link);
  return url.protocol === "http:" && url.hostname === "127.0.0.1" && url.port !== "" && url.port !== hostPort ? url.href : null;
}

export const ARTIFACT_DATA_STRINGS = [...FILTERS.map((f) => f.label), ...Object.values(KIND_NAMES), "1 byte", "{n} bytes", "Today, {time}", "Yesterday, {time}", "Verified", "With reservations"];

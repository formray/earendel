import type { Lang } from "@/i18n/i18n";
import { IMPORTED_MANY, IMPORTED_ONE, SETUP_LINES, SETUP_PATTERNS } from "./lines";

/** Past this depth a line keeps its own words (SetupModel.swift `setupText`). */
const MAX_DEPTH = 12;

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const MATCHERS = SETUP_PATTERNS.map(([it, en]) => ({
  it,
  en,
  regex: new RegExp(`^${escape(it).replaceAll("%@", "(.+?)")}$`, "s"),
}));

/** "9,4" → "9.4": an Italian decimal inside a translated line. */
const englishNumber = (value: string) => (/^[0-9]+,[0-9]+$/.test(value) ? value.replace(",", ".") : value);

/**
 * The setup's lines are written in Italian. In English a known line shows through its table entry, a line
 * with values through its pattern (each value translated too: an engine error inside a download failure),
 * an unknown line as it came.
 */
export function setupText(lang: Lang, line: string, depth = 0): string {
  if (lang !== "en" || !line || depth >= MAX_DEPTH) return line;
  const known = SETUP_LINES[line];
  if (known !== undefined) return known;
  for (const { it, en, regex } of MATCHERS) {
    const match = regex.exec(line);
    if (!match) continue;
    const values = match.slice(1).map((v) => setupText(lang, englishNumber(v), depth + 1));
    if (it === IMPORTED_MANY && values[0] === "1") return IMPORTED_ONE;
    let out = en;
    for (const v of values) out = out.replace("%@", () => v);
    return out;
  }
  return line;
}

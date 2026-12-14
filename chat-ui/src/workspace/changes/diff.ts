/** One line of a unified diff as Changes shows it, with its numbers before and after. */
export type DiffLine = { kind: "context" | "added" | "removed" | "hunk"; old?: number; new?: number; text: string };

const step = (n: number | undefined) => (n === undefined ? undefined : n + 1);

/**
 * The diff's lines with their numbers; the `---`/`+++` header and «\ No newline» notes are left out.
 * A hunk header that does not parse keeps its line and numbers nothing until the next one. A diff
 * without any hunk header (a new or deleted file, sent whole) is one hunk from line 1.
 */
export function diffLines(diff: string): DiffLine[] {
  const out: DiffLine[] = [];
  const lines = diff.split("\n");
  let inHunk = !lines.some((l) => l.startsWith("@@"));
  let old: number | undefined = inHunk ? 1 : undefined;
  let neu: number | undefined = inHunk ? 1 : undefined;
  for (const line of lines) {
    if (line.startsWith("@@")) {
      inHunk = true;
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
      old = m ? Number(m[1]) : undefined;
      neu = m ? Number(m[2]) : undefined;
      out.push({ kind: "hunk", text: line });
    } else if (!inHunk || line.startsWith("\\")) {
      continue;
    } else if (line.startsWith("+")) {
      out.push({ kind: "added", new: neu, text: line.slice(1) });
      neu = step(neu);
    } else if (line.startsWith("-")) {
      out.push({ kind: "removed", old, text: line.slice(1) });
      old = step(old);
    } else if (line.startsWith(" ")) {
      out.push({ kind: "context", old, new: neu, text: line.slice(1) });
      old = step(old);
      neu = step(neu);
    }
  }
  return out;
}

const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** True when `path` holds every word of `query`, without case or accents. */
export function matchesPath(path: string, query: string): boolean {
  const p = fold(path);
  return fold(query).split(/\s+/).filter(Boolean).every((w) => p.includes(w));
}

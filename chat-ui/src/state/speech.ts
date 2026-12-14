/** The words of an answer for Read Aloud (inventory 3.10): Markdown marks dropped, code blocks named. */
export function speechText(md: string, lang: "en" | "it" = "en"): string {
  const code = lang === "it" ? "(blocco di codice)" : "(code block)";
  const lines = md
    .replace(/```[\s\S]*?(```|$)/g, `\n${code}\n`)
    .replace(/\$\$[\s\S]*?\$\$/g, " ")
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/(\*\*|__|\*|_|~~)(\S[^\n]*?\S|\S)\1/g, "$2")
    .split("\n")
    .map((l) => l.replace(/^\s*(#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+|\|)/, "").replace(/\|/g, " ").trim())
    .filter((l) => l && !/^[-:| ]+$/.test(l));
  return lines.map((l) => (/[.!?:;]$/.test(l) ? l : l + ".")).join(" ").replace(/\s+/g, " ").replace(/:\./g, ":").trim();
}

/**
 * Read Aloud's text in pieces for `POST /voice/speak` (at most 4000 characters each): whole sentences
 * up to about `target` characters, so the first piece is spoken soon and the next is made meanwhile.
 * A sentence longer than `max` is cut between words.
 */
export function speechChunks(text: string, target = 400, max = 4000): string[] {
  const out: string[] = [];
  let cur = "";
  for (const sentence of text.split(/(?<=[.!?:;])\s+/)) {
    for (const piece of cutWords(sentence.trim(), max)) {
      if (!piece) continue;
      if (cur && cur.length + 1 + piece.length > target) {
        out.push(cur);
        cur = piece;
      } else cur = cur ? `${cur} ${piece}` : piece;
    }
  }
  if (cur) out.push(cur);
  return out;
}

function cutWords(s: string, max: number): string[] {
  const out: string[] = [];
  while (s.length > max) {
    const at = s.lastIndexOf(" ", max);
    const end = at > 0 ? at : max;
    out.push(s.slice(0, end));
    s = s.slice(end).trimStart();
  }
  out.push(s);
  return out;
}

/**
 * A streaming answer, cut where Markdown cannot change any more: every top-level block that a later
 * block already follows is final, so the page parses only the last one again as text arrives
 * (a 500-line answer costs 44 ms per parse; parsing it whole on every delta froze the page).
 * A cut is a blank line outside code fences and display math, followed by a line that starts at
 * column 0 (an indented line may continue a list item). The pieces joined give back the text.
 */
export function splitStreaming(md: string): { stable: string[]; tail: string } {
  const stable: string[] = [];
  let cut = 0;
  let fence: { char: string; len: number } | null = null;
  let math = false;
  let blank = false;
  const line = /[^\n]*\n|[^\n]+$/g;
  for (let m = line.exec(md); m; m = line.exec(md)) {
    const text = m[0].replace(/\n$/, "");
    const trimmed = text.trim();
    if (fence) {
      const close = /^ {0,3}(`{3,}|~{3,})\s*$/.exec(text);
      if (close && close[1]![0] === fence.char && close[1]!.length >= fence.len) fence = null;
      continue;
    }
    if (math) {
      if (trimmed.endsWith("$$")) math = false;
      continue;
    }
    if (!trimmed) {
      blank = true;
      continue;
    }
    if (blank && !/^\s/.test(text) && m.index > cut) {
      stable.push(md.slice(cut, m.index));
      cut = m.index;
    }
    blank = false;
    const open = /^ {0,3}(`{3,}|~{3,})/.exec(text);
    if (open) fence = { char: open[1]![0]!, len: open[1]!.length };
    else if (trimmed.startsWith("$$") && (trimmed === "$$" || !trimmed.slice(2).includes("$$"))) math = true;
  }
  return { stable, tail: md.slice(cut) };
}

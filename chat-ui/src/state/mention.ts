/** The `@` word the caret is in: a file of the chat's project is being named (inventory 2.12). */
export interface AtQuery {
  start: number;
  q: string;
}

export function atQuery(text: string, caret: number): AtQuery | null {
  const before = text.slice(0, caret);
  const m = /(^|\s)@([^\s@]*)$/.exec(before);
  if (!m) return null;
  return { start: before.length - m[2]!.length - 1, q: m[2]! };
}

/** The text without the `@` word (the picked file becomes a chip), and where the caret goes. */
export function replaceAt(text: string, at: AtQuery): { text: string; caret: number } {
  let end = at.start + 1 + at.q.length;
  if (text[end] === " " && (at.start === 0 || text[at.start - 1] === " ")) end++;
  return { text: text.slice(0, at.start) + text.slice(end), caret: at.start };
}

/** `fn` at most once per `ms` (the typing ping: «at most once a second», chat-protocol §4.2). */
export function throttle(fn: () => void, ms: number, now: () => number = Date.now): () => void {
  let last = -Infinity;
  return () => {
    const t = now();
    if (t - last < ms) return;
    last = t;
    fn();
  };
}

/**
 * A delivery's summary read as 0.5's report (developer_runtime/answer.rs `message`): the result in one or
 * two sentences on top, Arc's whole account inside the closed «What Arc did» row, and the host's notes as
 * short facts. The host writes the summary as the model's text, then a blank line and its notes as `- `
 * lines (chat_v1/runner.rs `summary_of`); a job stored before any other field keeps reading this way.
 */
export interface Report {
  /** The first sentence, with the second when the first is short; never cut inside code, a link or an address. */
  result: string;
  /** The model's whole text, the result included. */
  account: string;
  /** The host's notes, one per line, without their `- `. */
  facts: string[];
}

/** A first sentence shorter than this takes the next one with it (0.5's «Done.» before what was made). */
const SHORT = 60;

export function splitReport(summary: string): Report {
  const text = summary.trim();
  const paragraphs = text.split(/\n[ \t]*\n/);
  const last = paragraphs[paragraphs.length - 1] ?? "";
  const lines = last.split("\n").filter((l) => l.trim());
  const notes = lines.length > 0 && lines.every((l) => /^- /.test(l));
  const facts = notes ? lines.map((l) => l.slice(2).trim()) : [];
  const account = (notes ? paragraphs.slice(0, -1).join("\n\n") : text).trim();
  return { result: lead(account), account, facts };
}

/** The account's first sentence (and the second after a short first one). */
function lead(account: string): string {
  const first = sentenceEnd(account, 0);
  if (first < 0) return account;
  if (first >= SHORT) return account.slice(0, first).trim();
  const second = sentenceEnd(account, first);
  return account.slice(0, second < 0 ? account.length : second).trim();
}

/**
 * Where the sentence starting at `from` ends: just after a `.`, `!`, `?` or `…` that a space, a line end or
 * the text's end follows, outside a code span, a link's words or address, and a web address; -1 when none.
 */
function sentenceEnd(text: string, from: number): number {
  let code = false;
  let bracket = 0;
  let paren = 0;
  let address = false;
  for (let i = from; i < text.length; i++) {
    const c = text[i]!;
    if (address) {
      if (/\s/.test(c)) address = false;
      else continue;
    }
    if (c === "`") code = !code;
    if (code) continue;
    if (c === "[") bracket++;
    else if (c === "]" && bracket > 0) {
      bracket--;
      if (text[i + 1] === "(") {
        paren++;
        i++;
      }
      continue;
    } else if (c === ")" && paren > 0) paren--;
    if (bracket || paren) continue;
    if (/^https?:\/\//.test(text.slice(i, i + 8))) {
      address = true;
      continue;
    }
    if (".!?…".includes(c) && (i + 1 >= text.length || /\s/.test(text[i + 1]!)) && i > from) {
      return i + 1;
    }
  }
  return -1;
}

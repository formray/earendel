import type { Message, Source } from "@/contract";

/**
 * What an answer's `[n]` names (protocol 1.38.0, files 1.42.0): its `sources` part, the answer's first, each
 * source with the `index` the model read it under, a chat (`conversation_id`) or a file (`attachment_id`), and its
 * title, and since 1.45.0 the passages it read (the contract's `Source`). A kind a newer host adds is shown and
 * not opened, so the kind is any string here.
 */
export type AnswerSource = Omit<Source, "kind"> & { kind: Source["kind"] | (string & {}) };

const NONE: AnswerSource[] = [];
// By the parts' own objects: a streamed delta replaces only its text part, so the answer's sources stay the same
// value and its finished Markdown blocks are not drawn again.
const read = new WeakMap<object, AnswerSource[]>();

// One source once. Two under one number stay two: an imported b17 answer gave a table's card and a small CSV the
// same [n] (S2 1.45.0), and the model read both under it.
const same = (a: AnswerSource, b: AnswerSource) =>
  a.index === b.index &&
  a.kind === b.kind &&
  a.title === b.title &&
  (a.attachment_id ?? a.conversation_id) ===
    (b.attachment_id ?? b.conversation_id);

export function sourcesOf(m: Pick<Message, "parts">): AnswerSource[] {
  const parts = (m.parts as { type: string }[]).filter(
    (p) => p.type === "sources",
  );
  if (!parts.length) return NONE;
  const key = parts[0]!;
  const known = read.get(key);
  if (known && parts.length === 1) return known;
  const out: AnswerSource[] = [];
  for (const p of m.parts as { type: string; sources?: unknown }[])
    if (p.type === "sources" && Array.isArray(p.sources))
      for (const s of p.sources as AnswerSource[])
        if (s && typeof s.index === "number" && !out.some((x) => same(x, s)))
          out.push(s);
  out.sort((a, b) => a.index - b.index);
  if (parts.length === 1) read.set(key, out);
  return out;
}

/** Today's getDisplayTitle (Markdown/Source.svelte): a long title as its first 15 and last 10 characters. */
export const displayTitle = (title: string) =>
  !title
    ? "N/A"
    : title.length > 30
      ? `${title.slice(0, 15)}...${title.slice(-10)}`
      : title;

/** The link a `[n]` becomes in the Markdown tree, read back by the renderer's `a`. */
export const SOURCE_HREF = "#earendel-source:";
export const sourceIds = (href: string | undefined): number[] | null =>
  href?.startsWith(SOURCE_HREF)
    ? href.slice(SOURCE_HREF.length).split(",").map(Number)
    : null;

// «[1]», «[1, 2]», «[1][2]»: one token, as today's citation extension reads them.
const TOKEN = /\[\d+(?:\s*,\s*\d+)*\](?:\[\d+(?:\s*,\s*\d+)*\])*/g;

type Node = { type: string; value?: string; url?: string; children?: Node[] };

/**
 * A remark plugin: each `[n]` in the answer's prose whose numbers are all among `known` becomes a link to
 * `SOURCE_HREF` + the numbers. Code, links and anything else that is not plain text keep their brackets, and so
 * does a `[n]` that names no source.
 */
export function remarkSources(known: Set<number>) {
  const split = (value: string): Node[] => {
    const out: Node[] = [];
    let at = 0;
    for (const m of value.matchAll(TOKEN)) {
      const ids = [...new Set(m[0].match(/\d+/g)!.map(Number))];
      if (!ids.every((n) => known.has(n))) continue;
      if (m.index > at)
        out.push({ type: "text", value: value.slice(at, m.index) });
      out.push({
        type: "link",
        url: SOURCE_HREF + ids.join(","),
        children: [{ type: "text", value: m[0] }],
      });
      at = m.index + m[0].length;
    }
    if (at < value.length) out.push({ type: "text", value: value.slice(at) });
    return out;
  };
  const walk = (node: Node) => {
    if (!node.children) return;
    node.children = node.children.flatMap((c) => {
      if (c.type === "text" && c.value) return split(c.value);
      if (c.type !== "link" && c.type !== "linkReference") walk(c);
      return [c];
    });
  };
  return () => (tree: Node) => walk(tree);
}

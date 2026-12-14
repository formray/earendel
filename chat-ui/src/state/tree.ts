import type { Message } from "@/contract";

type Messages = Record<string, Message>;

/** Children of each parent ("" = roots), oldest first. */
export function childrenIndex(messages: Messages): Map<string, Message[]> {
  const index = new Map<string, Message[]>();
  for (const msg of Object.values(messages)) {
    const key = msg.parent_id ?? "";
    const list = index.get(key);
    if (list) list.push(msg);
    else index.set(key, [msg]);
  }
  for (const list of index.values()) list.sort((a, b) => a.created_at - b.created_at || (a.id < b.id ? -1 : 1));
  return index;
}

/** The deepest message under `id`, taking the newest child at each step. */
export function leafOf(messages: Messages, id: string, index = childrenIndex(messages)): string {
  let cur = id;
  const seen = new Set<string>();
  for (;;) {
    seen.add(cur);
    const kids = index.get(cur);
    const last = kids?.[kids.length - 1];
    if (!last || seen.has(last.id)) return cur;
    cur = last.id;
  }
}

/** The branch the person sees: `current` and its ancestors, oldest first (§3.2). */
export function visibleBranch(messages: Messages, current: string | null | undefined): Message[] {
  let leaf = current && messages[current] ? current : null;
  if (!leaf) {
    const index = childrenIndex(messages);
    const roots = index.get("");
    const last = roots?.[roots.length - 1];
    if (!last) return [];
    leaf = leafOf(messages, last.id, index);
  }
  const out: Message[] = [];
  const seen = new Set<string>();
  let cur: Message | undefined = messages[leaf];
  while (cur && !seen.has(cur.id)) {
    seen.add(cur.id);
    out.push(cur);
    cur = cur.parent_id ? messages[cur.parent_id] : undefined;
  }
  return out.reverse();
}

/** The message's siblings (same parent, same role), oldest first, and its position among them. */
export function siblingsOf(messages: Messages, msg: Message): { ids: string[]; index: number } {
  const ids = Object.values(messages)
    .filter((x) => (x.parent_id ?? "") === (msg.parent_id ?? "") && x.role === msg.role)
    .sort((a, b) => a.created_at - b.created_at || (a.id < b.id ? -1 : 1))
    .map((x) => x.id);
  return { ids, index: ids.indexOf(msg.id) };
}

import { create } from "zustand";
import type { KnowledgeItem, KnowledgeList } from "@/contract";
import { api } from "./store";

// Open WebUI's knowledge for «#», asked of the host for the typed letters 200 ms after the last one, as today's
// list asks (Commands/Knowledge.svelte: searchKnowledgeBases and searchKnowledgeFiles on a 200 ms debounce): the
// knowledge bases, then their files (host 1.37.0 `GET /knowledge?q=`, in that order). An answer for letters the
// person has since changed is dropped. No Open WebUI (503 open_webui_unavailable) or an older host: none.
//
// Today's list also has the chat folders (getFolderItems): from host 1.49.0 the menu takes them from the chat's own
// folder list, not from here (CommandMenu).

export const useKnowledge = create<{ items: KnowledgeItem[] }>(() => ({
  items: [],
}));

let timer: ReturnType<typeof setTimeout> | undefined;
let asked = "";

export function loadKnowledge(q: string): void {
  clearTimeout(timer);
  asked = q;
  timer = setTimeout(() => {
    api()
      .request<KnowledgeList>("GET", `/knowledge?q=${encodeURIComponent(q)}`)
      .then(
        (r) =>
          asked === q &&
          useKnowledge.setState({
            items: Array.isArray(r?.items) ? r.items : [],
          }),
        () => asked === q && useKnowledge.setState({ items: [] }),
      );
  }, 200);
}

/** The list closed: a pending ask is dropped (today's onDestroy clears the debounce). */
export function cancelKnowledge(): void {
  clearTimeout(timer);
  asked = "\u0000";
}

/** Today's isYoutubeUrl (utils/index.ts). */
export const isYoutubeUrl = (url: string) =>
  [
    "https://www.youtube.com",
    "https://youtu.be",
    "https://youtube.com",
    "https://m.youtube.com",
  ].some((p) => url.startsWith(p));

/** Today's isValidHttpUrl: an address the URL parser accepts, http or https. */
export function isValidHttpUrl(s: string): boolean {
  try {
    const u = new URL(s);
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

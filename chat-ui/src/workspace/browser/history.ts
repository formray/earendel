import { create } from "zustand";
import { shell } from "@/frame/shell";

/** The Browser section's page and its back and forward lists, for the page's own frame (no native view). */
export type BrowserHistory = { url: string | null; back: string[]; forward: string[] };

export const useBrowser = create<BrowserHistory>(() => ({ url: null, back: [], forward: [] }));

export function visit(h: BrowserHistory, url: string): BrowserHistory {
  if (h.url === url) return h;
  return { url, back: h.url ? [...h.back, h.url] : h.back, forward: [] };
}

export function goBack(h: BrowserHistory): BrowserHistory {
  const url = h.back[h.back.length - 1];
  return url === undefined ? h : { url, back: h.back.slice(0, -1), forward: h.url ? [h.url, ...h.forward] : h.forward };
}

export function goForward(h: BrowserHistory): BrowserHistory {
  const [url, ...rest] = h.forward;
  return url === undefined ? h : { url, back: h.url ? [...h.back, h.url] : h.back, forward: rest };
}

export const closePage = (): BrowserHistory => ({ url: null, back: [], forward: [] });

/** A hidden panel keeps its page. Closing the page or tab must discard it before another
 * chat can reveal the same native view while its own URL is still loading. */
export function disposeBrowserPage() {
  const native = shell()?.browser;
  if (native) void native.close();
  else useBrowser.setState(closePage());
}

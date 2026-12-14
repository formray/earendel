/** What the address field turns into a URL: a URL as typed, a host with `https://` first (`http://` on this Mac), else a DuckDuckGo search. */
export function browserUrl(typed: string): string | null {
  const text = typed.trim();
  if (!text) return null;
  if (/^(https?|file|about):/i.test(text)) return text;
  if (!text.includes(" ") && (text.includes(".") || text.startsWith("localhost"))) {
    const local = text.startsWith("localhost") || text.startsWith("127.0.0.1");
    return (local ? "http://" : "https://") + text;
  }
  return "https://duckduckgo.com/?q=" + encodeURIComponent(text);
}

/** A page on this Mac (a delivered page, a dev server): a plain browser tab can frame it. */
export function isLocalPage(url: string): boolean {
  try {
    const host = new URL(url).hostname;
    return host === "localhost" || host === "127.0.0.1" || host === "[::1]";
  } catch {
    return false;
  }
}

const SANDBOX = "allow-scripts allow-forms allow-popups allow-modals allow-downloads";

/**
 * The frame's sandbox. A page with the chat's own origin (a project file the host serves) runs with
 * an opaque origin, so it cannot reach the chat, its token or its storage; other pages keep theirs.
 */
export function frameSandbox(url: string, here: string): string {
  const own = new URL(url, here).origin === new URL(here).origin;
  return own ? SANDBOX : `${SANDBOX} allow-same-origin`;
}

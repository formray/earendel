/**
 * The live preview's server: one at a time, stopped when the shell's browser view that shows it closes
 * (EarendelWindow.openLivePreview stopped it when its window closed). The view reports its last URL on
 * `earendel:browser-closed`. The host serves each preview under a secret first path segment and may give
 * the next one the same port, so a preview is known by its origin and that segment.
 */
let shown: { scope: string; stop: () => Promise<unknown> } | null = null;

/** `http://127.0.0.1:52011/<secret>`, or null for what is not a URL. */
function scope(link: string): string | null {
  if (!URL.canParse(link)) return null;
  const url = new URL(link);
  return `${url.origin}/${url.pathname.split("/")[1] ?? ""}`;
}

/** Called before the view opens `url`, so the close of the preview it replaces is not taken for this one. */
export function showLive(url: string, stop: () => Promise<unknown>) {
  const s = scope(url);
  shown = s ? { scope: s, stop } : null;
}

/**
 * The host started another live page («Open» on a delivered page), which replaced the preview: the preview's
 * view closing must not stop it (B12: the host keeps one, and `live/stop` ended the page just asked for).
 */
export function replacedLive() {
  shown = null;
}

window.addEventListener("earendel:browser-closed", (e) => {
  if (!shown || scope(e.detail.url) !== shown.scope) return;
  const { stop } = shown;
  shown = null;
  // The host also stops it after its time limit: a failed stop changes nothing the person sees.
  void stop().catch(() => undefined);
});

/**
 * This window's identity for the host (`X-Earendel-Window`, as the Swift window's session id): the host
 * ties an Earendel check to the window that started it, and the person's typing in that window stops it.
 * One per tab, kept across reloads; the check page and the composer send the same one.
 */
const KEY = "EarendelCheckWindow";

export function windowId(): string {
  const kept = sessionStorage.getItem(KEY);
  if (kept) return kept;
  const id = crypto.randomUUID();
  sessionStorage.setItem(KEY, id);
  return id;
}

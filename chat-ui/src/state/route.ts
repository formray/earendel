import { useSyncExternalStore } from "react";

/**
 * The open conversation lives in the address: `#/c/<id>` (inventory 1.12: a link opens a chat;
 * hash routing works when the page is served as static files by the host or loaded by the shell).
 */
export function currentRoute(): string | null {
  // A temporary chat's id is `temporary:<id>` (host 1.39.0), in the address as typed or encoded.
  const id = "((?:temporary(?::|%3A|%3a))?[A-Za-z0-9_-]{1,64})";
  const m = location.hash ? new RegExp(`^#/c/${id}`).exec(location.hash) : new RegExp(`/c/${id}/?$`).exec(location.pathname);
  return m?.[1]?.replace(/%3A/i, ":") ?? null;
}

// New chat and switching between blank tabs can leave the address unchanged.
let selection = 0;

/** Capture the selection before an asynchronous first send. Also notice browser and page navigation. */
export function watchSelection() {
  const started = selection;
  const href = location.href;
  return () => selection === started && location.href === href;
}

export function navigate(id: string | null) {
  selection++;
  const hash = id ? `#/c/${id}` : "#/";
  if (location.hash !== hash) location.hash = hash;
}

const subscribe = (cb: () => void) => {
  window.addEventListener("hashchange", cb);
  return () => window.removeEventListener("hashchange", cb);
};

export const useRoute = () => useSyncExternalStore(subscribe, currentRoute);

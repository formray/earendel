import { create } from "zustand";
import { api, useStore } from "./store";

/**
 * The host's `GET /earendel/status` (a host route, not in the chat contract): what today's native
 * status bar reads. `line` and `activity` come already in the app's language.
 */
export type HostStatus = {
  /** "ready", "loading", "down" or "idle". */
  tone?: string;
  line?: string;
  activity?: string;
  ollama?: { reachable?: boolean };
  /** The models in memory, by role. */
  resident?: { role?: string; model?: string }[];
  busy?: { chat_id?: string; elapsed_ms?: number }[];
  /** The models' downloads and the cloud gate, for the chips that show them. */
  downloads?: unknown;
  cloud?: unknown;
};

/** undefined: not read yet; null: the host did not answer. */
export const useHostStatus = create<{ status: HostStatus | null | undefined }>(() => ({ status: undefined }));

export const STATUS_EVERY_MS = 3000;
let reading = false;
let again = false;

/** Reads the status now; a reading asked while one runs follows it (after a pause, a cloud choice…). */
export async function refreshHostStatus(): Promise<void> {
  if (reading) {
    again = true;
    return;
  }
  reading = true;
  try {
    const status = await api().host().request<HostStatus>("GET", "/status");
    useHostStatus.setState({ status: status ?? null });
  } catch {
    useHostStatus.setState({ status: null });
  } finally {
    reading = false;
    if (again) {
      again = false;
      void refreshHostStatus();
    }
  }
}

let followers = 0;
let timer: ReturnType<typeof setInterval> | undefined;
let unfollowSettings: (() => void) | undefined;

/**
 * Keeps the status current while the page shows: one reading every 3 s for every reader, as the
 * native bar did. Returns the function that stops following.
 */
export function followHostStatus(): () => void {
  followers += 1;
  if (followers === 1) {
    void refreshHostStatus();
    timer = setInterval(() => {
      if (document.visibilityState === "visible") void refreshHostStatus();
    }, STATUS_EVERY_MS);
    document.addEventListener("visibilitychange", onVisible);
    // The host writes `line` and `activity` in the app's language: a switch is read at once, again once the
    // host has saved it (its reply), not left to the next reading (rc.17 walk: the bar lagged the page).
    unfollowSettings = useStore.subscribe((s, before) => {
      if (s.settings !== before.settings) void refreshHostStatus();
    });
  }
  return () => {
    followers -= 1;
    if (followers > 0) return;
    clearInterval(timer);
    document.removeEventListener("visibilitychange", onVisible);
    unfollowSettings?.();
    unfollowSettings = undefined;
  };
}

function onVisible() {
  if (document.visibilityState === "visible") void refreshHostStatus();
}

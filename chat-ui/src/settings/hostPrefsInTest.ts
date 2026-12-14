import type { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { loadHostPrefs } from "./prefs";

// Tests only: a host that keeps the sixteen host choices in memory and answers GET and PATCH /preferences as
// session 2's 1.21.0 does (a PATCH answers the whole Preferences). It becomes the app's client; the other routes
// still reach the client a test set before, if any.

/** Installs the host and reads its part, as the app does once it is ready; returns what it keeps and was sent.
 *  Set `refuse` to have the next changes refused with that error (the host's `400 invalid` and its reason). */
export async function hostPrefsInTest(saved: Record<string, unknown> = {}) {
  const host = { saved: { ...saved }, sent: [] as unknown[], refuse: null as Error | null };
  const before = useStore.getState().api;
  const request = async (method: string, path: string, body?: unknown) => {
    if (path !== "/preferences") {
      if (!before) throw new Error("not connected");
      return before.request(method, path, body);
    }
    if (method === "PATCH") {
      host.sent.push(body);
      if (host.refuse) throw host.refuse;
      host.saved = { ...host.saved, ...(body as object) };
    }
    return host.saved;
  };
  useStore.setState({ api: { ...before, request } as ChatApi });
  await loadHostPrefs();
  return host;
}

import { ChatApi } from "@/api/client";

/**
 * The host's own routes the pages use as today (`/earendel/memory`, `/routines`, `/artifacts`, `/agents`,
 * `/projects`): the chat's session (its cookie, or the shell's bearer) reaches them as the Mac's one
 * person (chat contract 1.6.0 §2.2). Same token, the host's base instead of the chat API's.
 */
export function hostApi(api: ChatApi): ChatApi {
  return new ChatApi({ ...api.endpoint, base: api.base.replace(/\/chat\/v1\/?$/, "") });
}

/** This window's id, which the project routes want as the native app sent it (`X-Earendel-Window`). */
export const WINDOW_ID = crypto.randomUUID();

import { ApiError } from "@/api/client";
import { msg } from "@/i18n/i18n";

type T = (text: string, vars?: Record<string, string | number>) => string;

/** A host refusal can include shell or login details. Never echo it into a session or the dialog. */
export function sessionRefusal(error: unknown) {
  if (error instanceof ApiError) {
    if (error.code === "no_project") return msg("Open a chat in an existing project to use sessions.");
    if (error.code === "level") return msg("Sessions require the Open terminal level. Check Settings → Security.");
    if (error.code === "too_many") return msg("Close a terminal tab before connecting to another session.");
    if (error.status === 400) return msg("Check the session details and try again.");
    if (error.status === 404) return msg("Session not found. Refresh the list.");
  }
  return msg("Terminal sessions are unavailable. Check tmux and the selected program.");
}

/** Why a terminal did not open, in words: the fenced levels' rule, or the host's own reason when it cannot start or fence the shell. */
export function shellRefusal(t: T, e: unknown): string {
  if (e instanceof ApiError && e.status === 409 && e.code === "no_project")
    return t("At the Protected and Ask levels a terminal opens only in a chat's project folder, and this chat has none yet.");
  if (e instanceof ApiError && e.status === 503 && e.message !== e.code)
    return t("The terminal cannot open: {reason}", { reason: /[.!?]$/.test(e.message) ? e.message : e.message + "." });
  return t("I cannot open a terminal here.");
}

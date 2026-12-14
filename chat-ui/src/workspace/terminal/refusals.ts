import { ApiError } from "@/api/client";

type T = (text: string, vars?: Record<string, string | number>) => string;

/** Why a terminal did not open, in words: the fenced levels' rule, or the host's own reason when it cannot start or fence the shell. */
export function shellRefusal(t: T, e: unknown): string {
  if (e instanceof ApiError && e.status === 409 && e.code === "no_project")
    return t("At the Protected and Ask levels a terminal opens only in a chat's project folder, and this chat has none yet.");
  if (e instanceof ApiError && e.status === 503 && e.message !== e.code)
    return t("The terminal cannot open: {reason}", { reason: /[.!?]$/.test(e.message) ? e.message : e.message + "." });
  return t("I cannot open a terminal here.");
}

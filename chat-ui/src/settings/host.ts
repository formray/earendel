import { useCallback, useEffect, useState } from "react";
import { ApiError } from "@/api/client";
import { msg, translate, useLang, type Lang } from "@/i18n/i18n";
import { api, errorText } from "@/state/store";

// The host's own `/earendel/...` routes that Settings reads and writes (models, cloud, connectors,
// connected apps, capabilities). They have no generated contract: each page parses what it reads.
// Since session 2's identity layer (e17d56558) they answer the chat's session from the page's own origin;
// a host from before refuses it (403), and the page says so (gap A in the progress file).

/** The chat API's endpoint, one level up: the host's `/earendel`, with the same token or cookie. */
const host = () => api().host();

export type HostRead<T> = {
  data?: T;
  /** The host refused the chat session or does not have the route: the page says so, never guesses. */
  missing: boolean;
  error?: string;
  loading: boolean;
  reload: () => void;
};

/** True when the host answered that the chat cannot use this route (yet). */
export const isMissingRoute = (e: unknown) => e instanceof ApiError && (e.status === 401 || e.status === 403 || e.status === 404 || e.status === 405);

/** Reads `path` from the host and parses it with a module-level `parse`; reads again every `poll.every` ms while `poll.on`. */
export function useHostRead<T>(path: string, parse: (v: unknown) => T, poll?: { on: boolean; every: number }): HostRead<T> {
  const [state, setState] = useState<{ data?: T; missing: boolean; error?: string; loading: boolean }>({ missing: false, loading: true });
  const [round, setRound] = useState(0);
  const lang = useLang();
  const reload = useCallback(() => setRound((r) => r + 1), []);
  useEffect(() => {
    let live = true;
    host()
      .request<unknown>("GET", path)
      .then((v) => live && setState({ data: parse(v), missing: false, loading: false }))
      .catch((e) => live && setState((s) => ({ ...s, missing: isMissingRoute(e), error: isMissingRoute(e) ? undefined : readFailure(e, lang), loading: false })));
    return () => {
      live = false;
    };
  }, [path, parse, round, lang]);
  useEffect(() => {
    // A page the host refuses is not asked again and again.
    if (!poll?.on || state.missing) return;
    const id = setInterval(reload, poll.every);
    return () => clearInterval(id);
  }, [poll?.on, poll?.every, state.missing, reload]);
  return { ...state, reload };
}

/** One write to the host: the answer, or the reason in words, the refusal's own body (`{}` when it had none) and its
 * status (0 when no answer came: the engine may still have done it). */
export async function hostSend<T = Record<string, unknown>>(
  method: string,
  path: string,
  body?: unknown,
  headers?: Record<string, string>,
): Promise<{ ok: true; value: T } | { ok: false; reason: string; missing: boolean; answer: Record<string, unknown>; status: number }> {
  try {
    return { ok: true, value: await host().request<T>(method, path, method === "GET" ? undefined : (body ?? {}), headers) };
  } catch (e) {
    const answer = refusal(e);
    return { ok: false, reason: str(answer.detail) ?? str(answer.error) ?? str(answer.reason) ?? errorText(e), missing: isMissingRoute(e), answer, status: e instanceof ApiError ? e.status : 0 };
  }
}

/** Codes the host or the engine answer with instead of a sentence. */
const CODES: Record<string, string> = { engine_unavailable: msg("The engine is not answering yet: Earendel may still be starting it.") };

/** Why a read failed, in words: the host's own sentence, a known code said plainly, else the error as it came. */
function readFailure(e: unknown, lang: Lang): string {
  const body = refusal(e);
  const code = str(body.reason) ?? str(body.error);
  return str(body.detail) ?? (code && CODES[code] ? translate(lang, CODES[code]) : undefined) ?? code ?? errorText(e);
}

/** The JSON the host refused with: its `detail` (connectors), `error` or `reason` (cloud, verification). */
const refusal = (e: unknown): Record<string, unknown> => (e instanceof ApiError ? obj(e.body) : {});

// Small readers for the untyped answers.
export const obj = (v: unknown): Record<string, unknown> => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
export const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
export const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
export const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
export const bool = (v: unknown): boolean | undefined => (typeof v === "boolean" ? v : undefined);

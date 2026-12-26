import { msg } from "@/i18n/i18n";

/**
 * Why an answer failed, in a sentence a person reads (coordinator, 2026-12-04: «Arc could not answer. ValueError:
 * local_model_failed» in front of the person is not acceptable). The host stores the engine's error as `Kind: code`
 * (chat_v1/runner.rs `raised_text`; the codes are host/crates/core/src/ollama_stream.rs and job/src/ollama.rs); the
 * code goes under «Details», never in the sentence. A sentence the host wrote itself is shown as it is.
 */
export type Failure = { text: string; code: string | null };

const ENGINE_DOWN = msg("The model engine isn't running, so Arc couldn't answer. Earendel starts it on its own: try again in a moment, or open Settings › Diagnostics if it stays off.");

const SENTENCE: Record<string, string> = {
  local_model_unreachable: ENGINE_DOWN,
  engine_unreachable: ENGINE_DOWN,
  engine_silent: msg("The model engine stopped responding while Arc was answering. Try again; if it happens again, see Settings › Diagnostics."),
  cloud_project_failed: msg("The cloud model could not finish the project. Try again later or choose another model."),
  cloud_response_limit: msg("The requested answer length exceeds this cloud model’s limit. Lower max_tokens in Chat settings or choose another model."),
  cloud_auth: msg("The cloud provider denied access. Check the account and permissions in Settings › Models."),
  cloud_credit: msg("The provider reports insufficient credit. Check billing with the provider."),
  cloud_rate_limit: msg("The cloud provider reported a usage limit. Try again later or choose another model."),
  cloud_unavailable: msg("The cloud service is unavailable. Try again later or choose another model."),
  cloud_rejected: msg("The cloud provider rejected the request. Check the selected model or try another one."),
  cloud_budget: msg("The remaining daily budget cannot cover this request. Choose a local model or try tomorrow."),
  cloud_not_sent: msg("The request could not be sent. Check the cloud provider in Settings › Models."),
  local_model_failed: msg("The model stopped with an error before it could answer. Try again, or choose another model."),
  local_model_timeout: msg("The model took too long to answer, so Arc stopped waiting. Try again, or choose a lighter model."),
  local_model_truncated: msg("The model's answer was cut off before the end. Try again."),
  local_model_incomplete: msg("The model's answer was cut off before the end. Try again."),
  local_model_invalid: msg("The model's reply could not be read. Try again, or choose another model."),
  invalid_upstream_response: msg("The model's reply could not be read. Try again, or choose another model."),
  model_output_too_large: msg("The answer grew too long to keep. Ask for a shorter one, or split the request."),
  model_repeating: msg("The model started repeating itself, so Arc stopped it. Try again, or rephrase the request."),
  thinking_budget: msg("The model spent all its thinking time without answering. Try again with less reasoning."),
  project_context_too_large: msg("This chat is too long for the model to read at once. Start a new chat, or choose a model with more context."),
};

// «ValueError: local_model_failed», «local_model_timeout»: one code, maybe after the exception's kind.
const CODE = /^(?:[A-Z]\w*: )?([a-z][a-z0-9_]*)$/;
// What the host only names technically (S2's list, 2026-12-04): an exception («OSError: …», «UnicodeEncodeError: …»,
// «ValueError: invalid literal…»), a callback's own error («object: …»), a turn that broke («turn: …»).
const TECHNICAL = /^(?:[A-Z]\w*Error\b|object: |turn: |the turn ended unexpectedly: )/;

export function failureOf(error: string | null | undefined, engineDown: boolean): Failure {
  const raw = error?.trim() ?? "";
  const code = CODE.exec(raw)?.[1] ?? null;
  if (raw && !code && !TECHNICAL.test(raw)) return { text: raw, code: null };
  const refused = /^OSError\b/.test(raw) || /connection refused/i.test(raw);
  // The engine answered 503, or nothing at all: when it is down now, that is the cause the person can act on.
  if (refused || ((!raw || code === "local_model_failed") && engineDown)) return { text: ENGINE_DOWN, code: raw || null };
  return { text: (code && SENTENCE[code]) || msg("Arc could not answer."), code: raw || null };
}

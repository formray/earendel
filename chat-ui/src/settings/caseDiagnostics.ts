import { msg } from "@/i18n/i18n";
import { parseCloud } from "./cloud";
import { arr, num, obj, str } from "./host";

/** Sign-in alone is insufficient. Require the current engine's affirmative plan grant. */
export function parsePlan(value: unknown) {
  const state = parseCloud(value);
  if (state?.chatgpt?.state === "connected" && obj(obj(value).chatgpt).plan_usage !== true) {
    return { ...state, chatgpt: { ...state.chatgpt, state: "plan_disabled" } };
  }
  return state;
}

export function parseCases(value: unknown) {
  return arr(obj(value).cases).flatMap((item) => {
    const { id, title, at_ms } = obj(item);
    const at = num(at_ms);
    return typeof id === "string" && id && at !== undefined && Math.abs(at) <= 8.64e15 ? [{ id, title: str(title) ?? "", at }] : [];
  });
}

export const KINDS = {
  tool: msg("Tool"),
  job: msg("Project"),
  command: msg("Project command"),
  check: msg("Check"),
  write: msg("File write"),
  attachment: msg("Attachment"),
  download: msg("Download|diagnostics"),
  reopen: msg("In-app preview"),
  model: msg("Chat model receipt"),
  delegation: msg("External assignment"),
  proposal_request: msg("Change requested from agent"),
  proposal_review: msg("Agent review of proposed changes"),
  proposal: msg("Proposed changes"),
  finish: msg("End of request"),
};
type Kind = keyof typeof KINDS;
const isKind = (value: unknown): value is Kind => typeof value === "string" && Object.hasOwn(KINDS, value);

function parseToolsets(value: unknown) {
  const names = (v: unknown): v is string[] => Array.isArray(v) && v.length <= 128 &&
    v.every((item) => typeof item === "string" && /^[a-z0-9_]{1,64}$/.test(item));
  if (!Array.isArray(value) || value.length > 2) return null;
  const result = [];
  for (const item of value) {
    const { scope, menus, partial, offered, requested, outside } = obj(item);
    if ((scope !== "chat" && scope !== "project") || typeof menus !== "number" || !Number.isSafeInteger(menus) || menus < 0 ||
      typeof partial !== "boolean" || !names(offered) || !names(requested) || !names(outside)) return null;
    result.push({ scope, menus, partial, offered, requested, outside });
  }
  return result;
}

/** Rebuild the same fields we show. No transcript, title, tool input or extra field
 * returned by another host version can ride along to the send action. */
export function parsePreview(value: unknown) {
  const v = obj(value);
  const c = obj(v.case);
  if (v.ok !== true || typeof v.symptom !== "string" || !Array.isArray(c.events) || typeof c.status !== "string") return null;
  const events = c.events.flatMap((item) => {
    const e = obj(item);
    let project_context;
    if (e.project_context !== undefined) {
      const flags = obj(e.project_context);
      const { project_notes, project_history, next_check } = flags;
      if (e.kind !== "model" || Object.keys(flags).length !== 3 ||
        typeof project_notes !== "boolean" || typeof project_history !== "boolean" || typeof next_check !== "boolean") return [];
      project_context = { project_notes, project_history, next_check };
    }
    return isKind(e.kind) ? [{
      kind: e.kind, name: str(e.name) ?? null, outcome: str(e.outcome) ?? null,
      at_ms: num(e.at_ms) ?? null, duration_ms: num(e.duration_ms) ?? null,
      ...(project_context && { project_context }),
    }] : [];
  });
  if (events.length !== c.events.length) return null;
  const toolsets = c.toolsets === undefined ? undefined : parseToolsets(c.toolsets);
  if (toolsets === null) return null;
  return {
    case: {
      model: str(c.model) ?? null, requested: str(c.requested) ?? null, status: c.status,
      duration_ms: num(c.duration_ms) ?? null, first_token_ms: num(c.first_token_ms) ?? null, events,
      ...(toolsets && { toolsets }),
    },
    symptom: v.symptom,
  };
}

export function parseReport(value: unknown) {
  const { ok, model, facts, hypotheses, missing, next } = obj(value);
  if (ok !== true || typeof facts !== "string" || typeof hypotheses !== "string" || typeof missing !== "string" || typeof next !== "string") return null;
  if ([facts, hypotheses, missing, next].some((section) => !section.trim())) return null;
  return { model: str(model)?.trim() || null, facts, hypotheses, missing, next };
}

export type Preview = NonNullable<ReturnType<typeof parsePreview>>;
export type Report = NonNullable<ReturnType<typeof parseReport>>;

const WARNINGS = {
  interrupted: msg("Assignment interrupted"),
  quota: msg("Usage limit reached"),
  sign_in: msg("Agent sign-in required"),
  agent_failed: msg("Agent failed"),
  invalid_reply: msg("Invalid agent response"),
  unsafe_config: msg("Agent configuration refused"),
  launch_failed: msg("Agent could not start"),
  timed_out: msg("Timed out"),
  error: msg("Error"),
  failed: msg("Failed|diagnostics"),
  denied: msg("Denied"),
  edit_required: msg("Targeted edit required"),
  edit_source_missing: msg("Text to replace not found"),
  repeated_call: msg("Repeated call"),
  truncated: msg("Some events omitted due to size limit"),
};
export const isWarning = (code: string | null) => code !== null && Object.hasOwn(WARNINGS, code);

const OUTCOMES = {
  ...WARNINGS,
  pending: msg("Pending review"),
  applied: msg("Applied|diagnostics"),
  undone: msg("Undone|diagnostics"),
  ok: msg("Succeeded"),
  unknown: msg("Not recorded"),
  requested: msg("Requested"),
  loaded: msg("Preview loaded"),
  queued: msg("Queued"),
  running: msg("Running"),
  delivered: msg("Delivered"),
  stopping: msg("Stopping"),
  complete: msg("Completed"),
  stopped: msg("Stopped|diagnostics"),
  empty: msg("Empty response"),
};

export function outcome(code: string | null, kind?: Kind) {
  if (kind === "download" && code === "ok") return msg("Saved");
  return code && Object.hasOwn(OUTCOMES, code) ? OUTCOMES[code as keyof typeof OUTCOMES] : msg("Not recorded");
}

const PROBLEMS = {
  disabled: msg("Turn on cloud models to send this preview."),
  permission: msg("Reconnect and allow Earendel to use your ChatGPT plan."),
  network: msg("No reply from ChatGPT. Check your connection before trying again."),
  quota: msg("You reached your ChatGPT plan limit. Check usage and try again later."),
  unavailable: msg("This plan model is unavailable. Refresh the list and check your connection."),
  invalid: msg("The response was incomplete or unreadable. Review the case and try again."),
  sensitive: msg("Remove sensitive details from the description and preview it again."),
  changed: msg("The case changed. Prepare a new preview before sending it."),
};

export function problemText(code: unknown) {
  return typeof code === "string" && Object.hasOwn(PROBLEMS, code) ? PROBLEMS[code as keyof typeof PROBLEMS] : PROBLEMS.invalid;
}

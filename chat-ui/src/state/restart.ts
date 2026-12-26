import type { Message } from "@/contract";
import { msg, translate } from "@/i18n/i18n";
import { failureOf } from "@/ui/failure";
import type { ConvState } from "./conversation";

// Host chat::service::RESTARTED.
const RESTARTED = msg("Earendel restarted while this answer was being written.");
const RESUME = msg("Resume the interrupted project job");

export function jobErrorText(error: string, t: (key: string) => string): string {
  if (error === RESTARTED) return t(RESTARTED);
  // Older jobs stored “stage: code” instead of just the engine refusal.
  const reason = error.trim().replace(/^[\w.-]+:\s*(?=[a-z]+_\w+$)/, "");
  const failure = failureOf(reason, false);
  // Host prose may happen to match a UI label. Only localize generated explanations.
  return failure.code === null ? error : t(failure.text);
}

// restart_once stores a synthetic user turn. A manual resume has the same
// words, so require its precise link to the interrupted job and answer too.
export function isAutomaticResume(conv: ConvState | null, m: Message): boolean {
  if (!m.client_message_id?.startsWith("restart_") || !m.parent_id || !conv || m.conversation_id !== conv.conversation.id) return false;
  if (m.role !== "user" || m.status !== "complete" || m.attachments.length || m.references?.length || m.skills?.length) return false;
  const part = m.parts[0];
  if (m.parts.length !== 1 || part?.type !== "text" || (part.text !== RESUME && part.text !== translate("it", RESUME))) return false;
  const previous = conv.messages[m.parent_id];
  if (previous?.role !== "assistant" || previous.conversation_id !== m.conversation_id ||
      previous.status !== "failed" || previous.error !== RESTARTED) return false;
  const last = previous.parts.findLast(p => p.type === "job");
  if (last?.type !== "job" || m.client_message_id !== `restart_${last.job_id}`) return false;
  const job = conv.jobs[last.job_id];
  return job?.conversation_id === m.conversation_id && job.message_id === previous.id &&
    job.status === "failed" && job.error === RESTARTED;
}

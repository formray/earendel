import type { Approval, Attachment, ChatEvent, Conversation, Job, Message, Part, Snapshot } from "@/contract";

/** A conversation as the host last told it: the snapshot plus every event applied since (§5). */
export type ConvState = {
  conversation: Conversation;
  messages: Record<string, Message>;
  jobs: Record<string, Job>;
  approvals: Record<string, Approval>;
  attachments: Record<string, Attachment>;
  /** user message id → the job it was handed to as a correction. */
  corrections: Record<string, string>;
  /** assistant message id → when its turn started (\`turn.started\`'s time): a queued answer waited before. */
  started: Record<string, number>;
  /** Timestamps belong to progress events. Loading a snapshot is not progress. */
  progressAt?: Record<string, number>;
  /** One active answer per conversation. A hint never adds a transcript part. */
  preparingFile?: string;
  seq: number;
};

export type Applied = { state: ConvState } | { reload: string };

const byId = <T extends { id: string }>(items: T[]) => Object.fromEntries(items.map((i) => [i.id, i]));

// A snapshot can outlive job.correction_received. Index the anchors once so a
// user message can find its replies without searching every job on every token.
function answeredCorrections(jobs: Job[]) {
  const index: ConvState["corrections"] = {};
  for (const job of jobs) {
    for (const { after_message_id } of job.updates ?? []) {
      if (after_message_id !== job.message_id) index[after_message_id] = job.id;
    }
  }
  return index;
}

export function fromSnapshot(s: Snapshot): ConvState {
  return {
    conversation: s.conversation,
    messages: byId(s.messages),
    jobs: byId(s.jobs),
    approvals: byId(s.approvals),
    attachments: {},
    corrections: answeredCorrections(s.jobs),
    started: {},
    seq: s.seq,
  };
}

const RELOAD_MISSING = { reload: "missing_part" } as const;

/**
 * Applies one event. Pure: the previous state is never changed. Returns `{reload}` when the client
 * must fetch the snapshot again (a gap in seq, `snapshot_required`, or an event about something the
 * state does not have). Unknown event types are skipped (§0: clients ignore what they do not know).
 */
/** Every event that arrived within one frame, applied in order: one render instead of one per delta. */
export function applyEvents(state: ConvState, events: ChatEvent[]): Applied {
  for (const e of events) {
    const r = applyEvent(state, e);
    if ("reload" in r) return r;
    state = r.state;
  }
  return { state };
}

export function applyEvent(state: ConvState, e: ChatEvent): Applied {
  if (e.seq == null) return { state };
  if (e.seq <= state.seq) return { state };
  if (e.seq > state.seq + 1) return { reload: "gap" };
  const next: ConvState = { ...state, seq: e.seq };
  switch (e.type) {
    case "snapshot_required":
      return { reload: e.data.reason || "snapshot_required" };
    case "conversation.updated":
      next.conversation = e.data;
      return { state: next };
    case "message.created":
    case "message.updated":
      next.messages = { ...state.messages, [e.data.id]: e.data };
      return { state: next };
    case "part.added":
    case "part.updated": {
      const m = state.messages[e.data.message_id];
      if (!m || e.data.index < 0 || e.data.index > m.parts.length) return RELOAD_MISSING;
      const parts = m.parts.slice();
      parts[e.data.index] = e.data.part;
      next.messages = { ...state.messages, [m.id]: { ...m, parts } };
      return { state: next };
    }
    case "text.delta":
    case "thinking.delta": {
      const m = state.messages[e.data.message_id];
      const want = e.type === "text.delta" ? "text" : "thinking";
      const part = m?.parts[e.data.index];
      if (!m || !part || part.type !== want) return RELOAD_MISSING;
      const parts = m.parts.slice();
      parts[e.data.index] = { ...part, text: part.text + e.data.text } as Part;
      next.messages = { ...state.messages, [m.id]: { ...m, parts } };
      return { state: next };
    }
    case "turn.started": {
      const m = state.messages[e.data.message_id];
      if (!m) return { state: next };
      next.messages = { ...state.messages, [m.id]: { ...m, status: "running", model: e.data.model ?? m.model } };
      next.started = { ...state.started, [m.id]: e.at };
      delete next.preparingFile;
      return { state: next };
    }
    case "turn.activity": {
      const m = state.messages[e.data.message_id];
      if (m?.role === "assistant" && m.status === "running") {
        if (e.data.preparing_file) next.preparingFile = m.id;
        else if (state.preparingFile === m.id) delete next.preparingFile;
      }
      return { state: next };
    }
    case "turn.finished": {
      const m = state.messages[e.data.message_id];
      if (!m) return { state: next };
      if (state.preparingFile === m.id) delete next.preparingFile;
      next.messages = {
        ...state.messages,
        [m.id]: { ...m, status: e.data.status, error: e.data.error ?? m.error, usage: e.data.usage ?? m.usage },
      };
      return { state: next };
    }
    case "job.started":
    case "job.finished":
      next.jobs = { ...state.jobs, [e.data.id]: e.data };
      if (e.data.updates?.length) next.corrections = { ...state.corrections, ...answeredCorrections([e.data]) };
      return { state: next };
    case "job.progress":
      next.progressAt = { ...state.progressAt, [e.data.job_id]: e.at };
      return withJob(state, next, e.data.job_id, (j) => ({ ...j, progress: e.data.progress }));
    case "job.update": {
      const { job_id, update } = e.data;
      return withJob(state, next, job_id, (j) => {
        if (update.after_message_id !== j.message_id) {
          next.corrections = { ...state.corrections, [update.after_message_id]: job_id };
        }
        return { ...j, updates: [...(j.updates ?? []), update] };
      });
    }
    case "job.step":
      return withJob(state, next, e.data.job_id, (j) => {
        const step = e.data.step;
        const i = j.steps.findIndex((s) => s.seq === step.seq);
        const steps = i >= 0 ? j.steps.map((s, k) => (k === i ? step : s)) : [...j.steps, step].slice(-60);
        return { ...j, steps };
      });
    case "job.file_changed":
      return withJob(state, next, e.data.job_id, (j) => {
        const c = e.data.change;
        const i = j.changes.findIndex((x) => x.path === c.path);
        return { ...j, changes: i >= 0 ? j.changes.map((x, k) => (k === i ? c : x)) : [...j.changes, c] };
      });
    // An undo of these jobs in their folder (§4.8), by this chat or another client: «Undone» on their
    // cards until a redo (1.56.0, C1). A job this view does not hold is not asked for.
    case "job.undone":
      next.jobs = undoneJobs(state.jobs, e.data.job_ids, true);
      return { state: next };
    case "job.redone":
      next.jobs = undoneJobs(state.jobs, [e.data.job_id], false);
      return { state: next };
    case "job.correction_received":
      next.corrections = { ...state.corrections, [e.data.message_id]: e.data.job_id };
      return { state: next };
    case "approval.requested":
    case "approval.resolved":
      next.approvals = { ...state.approvals, [e.data.id]: e.data };
      return { state: next };
    case "attachment.updated":
      next.attachments = { ...state.attachments, [e.data.id]: e.data };
      return { state: next };
    default:
      return { state: next };
  }
}

/** `jobs` with each of `ids` it holds marked undone (`undone: true`) or not (no `undone`, as the host sends it). */
export function undoneJobs(jobs: Record<string, Job>, ids: readonly string[], undone: boolean): Record<string, Job> {
  const out = { ...jobs };
  for (const id of ids) {
    const j = out[id];
    if (!j) continue;
    const { undone: _was, ...rest } = j;
    out[id] = undone ? { ...rest, undone: true } : rest;
  }
  return out;
}

function withJob(state: ConvState, next: ConvState, id: string, f: (j: Job) => Job): Applied {
  const j = state.jobs[id];
  if (!j) return { reload: "missing_job" };
  next.jobs = { ...state.jobs, [id]: f(j) };
  return { state: next };
}

import type { Message, Part } from "@/contract";
import type { Assignment, FileCheck, Reviewer } from "@/workspace/api";

type Tool = Extract<Part, { type: "tool_call" }>;

export function receipt(call: Tool) {
  const started = /^delegate-([A-Za-z0-9_-]{1,64})$/.exec(call.call_id)?.[1];
  let final: unknown;
  let delivered = false;
  if (call.output) {
    try {
      const result = JSON.parse(call.output);
      final = result?.assignment_id;
      delivered = call.status === "ok" && Array.isArray(result?.files) && result.files.length > 0;
    } catch { /* a restart may leave only the original call id */ }
  }
  if (started && final && started !== final) return null;
  const id = started ?? final;
  if (typeof id !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(id)) return null;
  return { id, delivered };
}

export function delegationCall(m: Message) {
  return m.parts.find((part): part is Tool => part.type === "tool_call" && part.name === "delegate_edit");
}

export function assignmentName(agent: string, model?: string | null) {
  if (agent === "codex" && model === "gpt-6.3-astra") return "Codex · GPT-6.3 Astra";
  return agent === "claude" ? "Claude Code" : agent === "grok" ? "Grok" : "Codex";
}

function fields(data: unknown): Record<string, unknown> {
  return data && typeof data === "object" ? data as Record<string, unknown> : {};
}

// Only the named fields of the host receipt are displayable. Neither the connector
// arguments nor its output belong to the transcript's expandable tool details.
export function delegatedTools(m: Message, flow: Delegation | null) {
  const request = fields(delegationCall(m)?.arguments);
  const model = typeof request.model === "string" ? request.model : undefined;
  const available = Array.isArray(request.connectors)
    ? request.connectors.filter((v): v is string => typeof v === "string" && !!v.trim()) : [];
  const rows = flow ? [flow.original, ...flow.earlier, flow.revision, ...flow.reviews] : [];
  const calls = m.parts.flatMap(p => {
    if (p.type !== "tool_call" || p.name !== "delegate_connector") return [];
    const a = fields(p.arguments);
    if ((a.agent !== "codex" && a.agent !== "claude" && a.agent !== "grok") || typeof a.tool !== "string") return [];
    const title = typeof a.title === "string" && a.title ? a.title : a.connector;
    if (typeof title !== "string" || !title) return [];
    const row = rows.find(row => row?.id === a.assignment_id && row?.agent === a.agent);
    const agent = assignmentName(a.agent, row?.model ?? (typeof a.model === "string" ? a.model : model));
    const sceneUnavailable = a.connector === "blender" && p.status === "error" && p.output === "scene_unavailable";
    return [{ id: p.call_id, agent, title, tool: a.tool, status: p.status, started: p.started_at,
      ...(a.connector === "blender" && { sceneUnavailable }) }];
  });
  return { model, available, calls };
}
export type DelegatedTools = ReturnType<typeof delegatedTools> & { waiting: boolean };

// One host read, shared by every transcript card and the task panel in the active chat.
// We never reconstruct a proposal, a decision or a provider verdict from assistant prose.
export type Delegations = {
  conversation: string;
  project: string;
  rows: Assignment[];
  plans: Record<string, Reviewer>;
  checks: Record<string, FileCheck>;
  waiting: string[];
};

export function delegation(feed: Delegations, id: string) {
  const { rows, plans, checks, waiting } = feed;
  const editor = (key: string) => rows.find(r => r.id === key && r.mode === "edit" && r.agent === "codex");
  const requested = editor(id);
  const original = requested?.revision_of ? editor(requested.revision_of) : requested;
  if (!original) return null;
  const revision = rows.find(r => r.revision_of === original.id && r.mode === "edit" && r.agent === "codex");
  const latest = revision ?? original;
  const reports = (edit: Assignment) => rows.filter(r => r.mode === "review" && r.source_id === edit.id)
    .sort((a, b) => a.started_at - b.started_at);
  const reviews = reports(latest);
  const earlier = revision ? reports(original) : [];
  const review = reviews.at(-1);
  const active = reviews.find(r => r.status === "running") ?? (latest.status === "running" ? latest : undefined);
  const pending = waiting.includes(latest.id);
  // A blocked first review can be requested manually. A blocked correction
  // has an actual report of defects and must not promote the old version.
  const stopped = original.repair_state === "blocked" && !revision && reviews.some(r => r.verdict === "changes_requested");
  const missing = original.repair_state === "launched" && !revision;
  // Never bring the original decision back while a correction is queued, interrupted
  // or missing. A failed correction must not make the older copy look current.
  const superseded = !revision && (original.repair_state === "queued" || stopped || missing);
  const check = checks[latest.id];
  return { original, revision, latest, earlier, reviews, review, active, stopped, missing, superseded,
    pending, plan: plans[latest.id], check, changing: !!active || pending || superseded };
}
export type Delegation = NonNullable<ReturnType<typeof delegation>>;

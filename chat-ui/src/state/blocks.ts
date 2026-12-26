import type { Approval, Job, Message, NoticeLevel, Part } from "@/contract";

type ToolPart = Extract<Part, { type: "tool_call" }>;

/** How an answer is drawn: quiet blocks in the order the parts came (chat like Claude desktop). */
export type Block =
  | { kind: "thinking"; index: number; part: Extract<Part, { type: "thinking" }> }
  | { kind: "tools"; index: number; parts: ToolPart[] }
  | { kind: "text"; index: number; text: string }
  | { kind: "file"; index: number; attachment_id: string }
  | { kind: "job"; index: number; job_id: string; approvals: string[]; files: string[] }
  | { kind: "approval"; index: number; approval_id: string }
  | { kind: "notice"; index: number; level: NoticeLevel; text: string };

export function groupParts(parts: Part[]): Block[] {
  const out: Block[] = [];
  let job: Extract<Block, { kind: "job" }> | null = null;
  parts.forEach((p, index) => {
    const last = out[out.length - 1];
    switch (p.type) {
      case "thinking":
        out.push({ kind: "thinking", index, part: p });
        break;
      case "tool_call":
        if (last?.kind === "tools") last.parts.push(p);
        else out.push({ kind: "tools", index, parts: [p] });
        break;
      case "text":
        out.push({ kind: "text", index, text: p.text });
        break;
      case "job":
        job = { kind: "job", index, job_id: p.job_id, approvals: [], files: [] };
        out.push(job);
        break;
      case "approval":
        if (job) job.approvals.push(p.approval_id);
        else out.push({ kind: "approval", index, approval_id: p.approval_id });
        break;
      case "file":
        if (job) job.files.push(p.attachment_id);
        else out.push({ kind: "file", index, attachment_id: p.attachment_id });
        break;
      case "notice":
        out.push({ kind: "notice", index, level: p.level, text: p.text });
        break;
      default:
        break; // an unknown part type is skipped (§0)
    }
  });
  return out;
}

export const TOOL_LABEL: Record<string, string> = {
  query_table: "Reading the table",
  search_document: "Searching the documents",
  /** «#» knowledge searched in Open WebUI (1.48.0): shown only when the search is slow, or failed. */
  search_knowledge: "Searching the knowledge",
  write_file: "Writing a file",
  view_file: "Looking at the picture",
  search_web: "Searching the web",
  fetch_url: "Reading a web page",
  run_command: "Running a command",
  start_project: "Starting the project",
  delegate_edit: "Delegating an edit to Codex",
  ask_person: "Asking you",
  remember: "Proposing a memory",
};
export const toolLabel = (name: string) => TOOL_LABEL[name] ?? "Using a tool";

/**
 * What Arc did with a tool, said in words as 0.5 says it («Searched the web twice»; 6c, rc.1 3.16): once, twice,
 * then {n}. A tool not listed is «Used a tool».
 */
export const TOOL_DONE: Record<string, [string, string, string]> = {
  query_table: ["Queried the table", "Queried the table twice", "Queried the table {n} times"],
  search_document: ["Searched the documents", "Searched the documents twice", "Searched the documents {n} times"],
  search_knowledge: ["Searched the knowledge", "Searched the knowledge twice", "Searched the knowledge {n} times"],
  write_file: ["Wrote a file", "Wrote 2 files", "Wrote {n} files"],
  view_file: ["Looked at a picture", "Looked at 2 pictures", "Looked at {n} pictures"],
  search_web: ["Searched the web", "Searched the web twice", "Searched the web {n} times"],
  fetch_url: ["Read a web page", "Read 2 web pages", "Read {n} web pages"],
  run_command: ["Ran a command", "Ran 2 commands", "Ran {n} commands|chat"],
  start_project: ["Started the project", "Started the project twice", "Started the project {n} times"],
  delegate_edit: ["Delegated an edit to Codex", "Delegated two edits to Codex", "Delegated {n} edits to Codex"],
  ask_person: ["Asked you", "Asked you twice", "Asked you {n} times"],
  remember: ["Proposed a memory", "Proposed 2 memories", "Proposed {n} memories"],
};
const USED: [string, string, string] = ["Used a tool", "Used 2 tools", "Used {n} tools|chat"];

/** The keys that say a round's tools in words, each kind once in the order first used: `[key, n]` to translate. */
export function toolsDone(names: string[]): [string, number][] {
  const counts = new Map<string, number>();
  for (const n of names) {
    const kind = TOOL_DONE[n] ? n : "";
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return [...counts].map(([kind, n]) => {
    const words = TOOL_DONE[kind] ?? USED;
    return [words[n === 1 ? 0 : n === 2 ? 1 : 2], n];
  });
}

export const PHASE_LABEL: Record<string, string> = {
  preparing: "Preparing",
  brief: "Reading the request",
  checking_brief: "Checking the plan",
  first_action: "Starting work",
  preparing_file: "Preparing a file",
  preparing_edit: "Preparing an edit",
  generation: "Writing the code",
  generating_content: "Writing the content",
  check: "Running checks",
  review: "Reviewing the result",
  export: "Packing the delivery",
};

export type Live = { label: string; since: number; round?: number; limit?: number; preparingJob?: string };

type ActiveJob = Pick<Job, "progress" | "status"> & Partial<Pick<Job, "steps" | "id">>;

/** Generation includes time spent reasoning before any file or edit is proposed. */
export function jobPhaseLabel(job: ActiveJob): string {
  const phase = job.progress?.phase;
  const latest = job.steps?.at(-1);
  if ((phase === "first_action" || phase === "generation") && latest?.kind === "thinking" && latest.status === "running")
    return "Thinking";
  return (phase && PHASE_LABEL[phase]) || "Working on the project";
}

/** Every label `liveActivity` can return, for the translation test. */
export const LIVE_LABELS = ["Waiting for the previous answer", "Waiting for your answer", "Stopping", "Working on the project", "Thinking", "Writing", "Using a tool"];

/**
 * The one live line of a running answer: what Arc is doing now, timed from the turn's start.
 * Never empty: with nothing yet to show it says Thinking (founder, 2026-11-30).
 */
export function liveActivity(
  m: Pick<Message, "status" | "created_at" | "parts">,
  jobs: Record<string, ActiveJob>,
  approvals: Record<string, Pick<Approval, "status">>,
  started?: number,
  preparingFile = false,
): Live {
  if (m.status === "queued") return { label: "Waiting for the previous answer", since: m.created_at };
  const since = started ?? m.created_at;
  if (m.parts.some((p) => p.type === "approval" && approvals[p.approval_id]?.status === "pending"))
    return { label: "Waiting for your answer", since };
  const last = m.parts[m.parts.length - 1];
  const jobPart = [...m.parts].reverse().find((p) => p.type === "job");
  const job = jobPart?.type === "job" ? jobs[jobPart.job_id] : undefined;
  if (job && (job.status === "running" || job.status === "stopping")) {
    if (job.status === "stopping") return { label: "Stopping", since };
    const pr = job.progress;
    const label = jobPhaseLabel(job);
    const live: Live = { label, since };
    if (pr?.round) live.round = pr.round;
    if (pr?.round_limit) live.limit = pr.round_limit;
    if (job.id && (pr?.phase === "preparing_file" || pr?.phase === "preparing_edit")) live.preparingJob = job.id;
    return live;
  }
  if (preparingFile && m.status === "running") return { label: "Preparing a file", since };
  if (!last) return { label: "Thinking", since };
  if (last.type === "thinking") return { label: "Thinking", since };
  if (last.type === "tool_call" && last.status === "running") return { label: toolLabel(last.name), since };
  if (last.type === "text") return { label: "Writing", since };
  return { label: "Thinking", since };
}

import { newId } from "@/api/client";
import type { Job, Message, Snapshot } from "@/contract";
import { appLang, msg, translate } from "@/i18n/i18n";
import { sidebarId } from "@/state/lanes";
import { api, CLIENT_ID, useStore } from "@/state/store";
import { git } from "./api";

type Task = { text: string; lane?: string; ready?: boolean; answer?: string };
export type Pair = { id: string; project: string; home: string; model: string; tasks: [Task, Task] };
export type Assignment = {
  status: "pending" | "running" | "delivered" | "failed" | "stopped" | "none" | "undone";
  text: string;
  jobs: Job[];
};
export type PairView = { pair: Pair; rows: Assignment[] };
export type PairAction = { tasks: [string, string]; model: string } | "inspect" | "next" | "after-stop";

const key = (project: string) => "earendel.pair.v1:" + project;
const suffix = (p: Pair, n: number) => (n === 0 ? "a_" : "b_") + p.id;
export const chatOf = (p: Pair, n: number) => "agent_" + suffix(p, n);
const clientId = (p: Pair, n: number) => "pair_" + suffix(p, n);
export const branchOf = (p: Pair, n: number) => "earendel/agent-" + (n === 0 ? "a-" : "b-") + p.id.slice(0, 12);
const mismatch = msg("The worktree, branch or chat has changed. Check both assignments before continuing.");
const stale = msg("This queue has changed. Open it again.");
function check(value: unknown, why = mismatch): asserts value {
  if (!value) throw new Error(translate(appLang(), why));
}

function parsePair(project: string, raw: string | null): Pair | null {
  if (raw === null) return null;
  const p: Pair = JSON.parse(raw);
  check(p.project === project && typeof p.home === "string" && sidebarId(p.home) === project && /^[0-9a-f]{32}$/.test(p.id) &&
    typeof p.model === "string" && Array.isArray(p.tasks) && p.tasks.length === 2 &&
    p.tasks.every(t => typeof t.text === "string" && (t.answer ? t.ready && typeof t.answer === "string" : t.text.trim()) &&
      (!t.lane ? !t.ready : validLane(p, t.lane))));
  return p;
}

function validLane(p: Pair, lane: string) {
  const prefix = p.home + "/.worktrees/";
  return lane.startsWith(prefix) && /^[a-z0-9-]+$/.test(lane.slice(prefix.length));
}
export const loadPair = (project: string) => parsePair(project, localStorage.getItem(key(project)));

/** Remove only the local queue. A sent message and its worktree always stay with the host. */
export function clearPair(project: string, id: string) {
  check(loadPair(project)?.id === id, stale);
  localStorage.removeItem(key(project));
}

function available(model: string) {
  check(useStore.getState().models?.models.some(m => m.id === model && m.available && !m.cloud && !m.base),
    msg("Choose a local model installed on this Mac."));
}

/** Only the exact first turn belongs to this queue, even after later questions or a manual retry. */
function describe(pair: Pair, n: number, snapshot?: Snapshot): Assignment {
  const task = pair.tasks[n]!;
  const pending: Assignment = { status: "pending", text: task.text, jobs: [] };
  if (!snapshot) {
    check(!task.ready);
    return pending;
  }
  const { conversation: chat, messages, jobs } = snapshot;
  check(chat.id === chatOf(pair, n) && chat.project === task.lane);
  const user = messages.find(m => m.role === "user" && m.client_message_id === clientId(pair, n));
  if (!user) {
    check(!task.answer && !messages.length && !jobs.length && !chat.current_message_id && !chat.archived && chat.model === pair.model);
    return pending;
  }
  const answer = messages.find(m => m.role === "assistant" && m.parent_id === user.id && (!task.answer || task.answer === m.id));
  check(answer && user.conversation_id === chat.id && !user.parent_id && answer.conversation_id === chat.id);
  const own = jobs.filter(j => j.conversation_id === chat.id && j.message_id === answer.id);
  check(own.every(job => job.project_dir.endsWith("/" + task.lane)));
  const last = own.at(-1);
  const status = answer.status === "running" || answer.status === "queued" || own.some(j => j.status === "running" || j.status === "stopping") ? "running"
    : answer.status === "failed" || last?.status === "failed" ? "failed"
    : answer.status === "stopped" || last?.status === "stopped" ? "stopped"
    : last?.undone ? "undone" : last?.status === "delivered" ? "delivered" : "none";
  remember(task, answer);
  return { status, text: user.parts.filter(p => p.type === "text").map(p => p.text).join("\n"), jobs: own };
}

function remember(task: Task, answer: Message) {
  task.answer = answer.id;
  task.text = ""; // No second copy of the person's request after acknowledgement.
}

/** Local storage journals the intent before any write to the host. The generated branch names,
 * chat ids and idempotent client ids reconcile lost replies without repeating accepted work. */
async function step(project: string, action: PairAction, expected?: string): Promise<PairView> {
  const storage = key(project);
  let raw = localStorage.getItem(storage);
  const current = () => check(localStorage.getItem(storage) === raw, stale);
  const save = (p: Pair) => {
    current();
    const next = JSON.stringify(p);
    if (raw !== next) localStorage.setItem(storage, next);
    raw = next;
  };
  let pair: Pair;
  if (typeof action === "object") {
    check(!raw && action.tasks.every(text => text.trim()), stale);
    available(action.model);
    const home = await git.status({ project });
    check(home.repo && !home.lane && sidebarId(home.project) === project, msg("Open a Git project to coordinate two agents."));
    pair = { id: newId(), project, home: home.project, model: action.model, tasks: [{ text: action.tasks[0] }, { text: action.tasks[1] }] };
    save(pair);
  } else {
    const saved = parsePair(project, raw);
    check(saved && (!expected || saved.id === expected), stale);
    pair = saved;
  }
  const { tasks, model } = pair;
  if (action !== "inspect" && tasks.some(t => !t.ready)) {
    available(model);
    // addWorktree can make an initial commit for an unborn repository. Here we only
    // branch from an existing, checked-out local head, including on a resumed setup.
    const { branches } = await git.branches({ project });
    check(branches.some(b => b.checked_out && !b.is_remote && b.worktree_project === pair.home),
      msg("Check out a branch with a commit before starting the queue."));
    const { worktrees } = await git.worktrees({ project });
    for (const [n, task] of tasks.entries()) {
      const branch = branchOf(pair, n);
      const found = worktrees.find(w => w.branch === branch && !w.is_main && !w.detached);
      check(!task.lane || found?.project === task.lane);
      current();
      // B starts from A's branch before A receives any work. No checkout or merge of the home branch.
      const lane = found ?? await git.addWorktree({ project, branch, base: n ? branchOf(pair, 0) : null });
      check(lane.branch === branch && validLane(pair, lane.project) && (!n || lane.project !== tasks[0].lane));
      task.lane = lane.project;
      save(pair);
    }
    for (const [n, task] of tasks.entries()) {
      if (task.ready) continue;
      current();
      const id = chatOf(pair, n);
      const chat = await api().createConversation({ id, project: task.lane, model });
      check(chat.id === id && chat.project === task.lane);
      task.ready = true;
      save(pair);
    }
  }
  const snapshots = await Promise.all(tasks.map((task, i) => task.ready ? api().snapshot(chatOf(pair, i)) : undefined));
  const rows = snapshots.map((snapshot, i) => describe(pair, i, snapshot));
  save(pair);
  const view = { pair, rows };
  const n = rows.findIndex(row => row.status === "pending");
  if (action === "inspect" || n < 0 || rows.some(row => row.status === "running")) return view;
  if (n === 1 && rows[0]!.status !== "delivered" && action !== "after-stop") return view;
  check(!snapshots.some(s => s?.messages.some(m => m.status === "running" || m.status === "queued") ||
    s?.jobs.some(j => j.status === "running" || j.status === "stopping")), msg("Wait for the other turn in this queue to finish."));
  const task = tasks[n]!;
  const branch = branchOf(pair, n);
  const { worktrees } = await git.worktrees({ project });
  check(worktrees.some(w => !w.detached && !w.is_main && w.branch === branch && w.project === task.lane));
  const lane = await git.status({ project: task.lane });
  check(lane.repo && lane.lane && lane.project === task.lane && lane.main_project === pair.home && lane.branch === branch && !lane.changed);
  const id = chatOf(pair, n);
  // A queued chat might have moved or been used while Git was responding.
  const row = describe(pair, n, await api().snapshot(id));
  check(row.status === "pending");
  current();
  available(model);
  const { assistant, user } = await api().send(id, {
    client_message_id: clientId(pair, n), text: task.text, model, tools: { web_search: false },
    attachments: [], references: [], skills: [], client_id: CLIENT_ID,
  });
  check(user?.client_message_id === clientId(pair, n) && assistant.conversation_id === id && assistant.parent_id === user.id);
  remember(task, assistant);
  save(pair);
  rows[n] = { ...row, status: "running" };
  return view;
}

export function updatePair(project: string, action: PairAction, expected?: string): Promise<PairView> {
  const run = () => step(project, action, expected);
  return navigator.locks ? navigator.locks.request(key(project), run) : run();
}

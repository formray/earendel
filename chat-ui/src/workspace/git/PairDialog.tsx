import { useEffect, useState } from "react";
import { GitBranch } from "lucide-react";
import type { Job } from "@/contract";
import { msg, useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, Dialog, Notice, Select, TextArea } from "@/kit";
import { useProjectName } from "@/state/projects";
import { navigate } from "@/state/route";
import { useStore } from "@/state/store";
import { review } from "../api";
import { DiffView } from "../changes/DiffView";
import { jobRows, reviewRows, type ChangeRow } from "../changes/rows";
import { branchOf, chatOf, type Assignment, type Pair } from "./pair";
import { forgetQueue, runQueue, usePairQueue } from "./pairQueue";
import { closeWorktreeDialog } from "./store";

const words: Record<Assignment["status"], string> = {
  pending: msg("Waiting in queue"), running: msg("Running"), delivered: msg("Delivered"),
  stopped: msg("Stopped"), failed: msg("Failed"), none: msg("Reply without a project job"), undone: msg("Undone"),
};

/** A review describes the latest job in the lane. Never attach a later turn to an earlier assignment. */
function JobChanges({ job, project }: { job: Job; project: string }) {
  const t = useT();
  const [files, setFiles] = useState<ChangeRow[] | "loading" | null>(null);
  const finished = job.status !== "running" && job.status !== "stopping" && !job.undone;
  async function load() {
    if (files !== null) return;
    setFiles("loading");
    try {
      const result = await review.get(job.id);
      setFiles(result.job_id === job.id && result.project_id === project
        ? reviewRows(result).filter(f => !result.changed_outside?.includes(f.path)) : []);
    } catch { setFiles([]); }
  }
  return jobRows(job).map(change => {
    const needsReview = finished && (!change.diff || change.truncated);
    const file = needsReview && Array.isArray(files) ? files.find(f => f.path === change.path) : undefined;
    return (
      <details key={change.path} className="mt-2 border-t border-line pt-2"
        onToggle={event => { if (event.currentTarget.open && needsReview) void load(); }}>
        <summary className="cursor-pointer [overflow-wrap:anywhere]">
          <span className="font-mono text-caption">{change.path}</span>
          {(change.plus > 0 || change.minus > 0) && <>
            <span className="ml-2 text-ok">+{change.plus}</span> <span className="text-bad">−{change.minus}</span>
          </>}
        </summary>
        {needsReview && !change.diff && !file
          ? <p className="py-1 text-caption text-muted">{Array.isArray(files) ? t("Open the chat to review the current changes.") : t("Loading…")}</p>
          : <DiffView row={file ?? change} />}
      </details>
    );
  });
}

function TaskRow({ pair, n, row }: { pair: Pair; n: number; row?: Assignment }) {
  const t = useT();
  const task = pair.tasks[n]!;
  // The review API uses the sidebar project ID, followed by the same lane suffix.
  const project = task.lane && pair.project + task.lane.slice(pair.home.length);
  return (
    <section className="min-w-0 rounded-control border border-line p-3 text-[13px]">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="font-semibold">{n ? t("Agent B") : t("Agent A")}</h3>
        <span className="text-muted">{row ? t(words[row.status]) : t("Status unavailable")}</span>
        {task.ready && <Button className="ml-auto" size="xs" onClick={() => {
          closeWorktreeDialog();
          navigate(chatOf(pair, n));
        }}>{t("Open chat")}</Button>}
      </div>
      <p className="my-1.5 flex items-center gap-1 text-caption text-muted">
        <GitBranch size={13} aria-hidden /> <span className="truncate">{branchOf(pair, n)}</span>
      </p>
      <p className="max-h-28 overflow-auto whitespace-pre-wrap [overflow-wrap:anywhere]">{row?.text || task.text}</p>
      {project && row?.jobs.map(job => <JobChanges key={job.id + job.status} job={job} project={project} />)}
    </section>
  );
}

export function PairDialog({ project }: { project: string }) {
  const t = useT();
  const name = useProjectName();
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const [selected, setSelected] = useState("");
  const [confirm, setConfirm] = useState(false);
  const list = useStore(s => s.models);
  const options = (list?.models ?? []).filter(m => m.available && !m.cloud && !m.base).map(m => ({ id: m.id, label: m.name }));
  const model = selected || options.find(o => o.id === list?.default)?.id || options[0]?.id || "";
  const panel = usePairQueue(s => s[project]);
  useEffect(() => { void runQueue(project, "inspect"); }, [project]);
  const { pair, rows, error } = panel ?? {};
  const busy = !panel || panel.busy;
  const active = !error && rows?.some(r => r.status === "running");
  const pending = !rows || rows.some(r => r.status === "pending");
  const interrupted = rows && rows[0]!.status !== "pending" && rows[0]!.status !== "delivered" && !active;
  if (confirm && pair) return (
    <ConfirmDialog title={t("Clear queue?")} text={t("Unsent assignments will be discarded. Chats, worktrees and running jobs stay as they are.")}
      action={t("Clear queue")} danger onClose={() => setConfirm(false)} onConfirm={() => {
        forgetQueue(project, pair.id);
        setA("");
        setB("");
      }} />
  );
  return (
    <Dialog tall width={570} title={t("Coordinate two agents")}
      description={pair ? name(project) + " · " + (list?.models.find(m => m.id === pair.model)?.name ?? t("Local model")) :
        t("Each agent gets a chat and a worktree from the latest commit in {name}. A runs first, then B. Web search is off. You decide what to merge.", { name: name(project) })}
      onClose={closeWorktreeDialog}
      footer={<>
        {pair && <Button className="mr-auto" variant="quiet" disabled={busy} onClick={() => setConfirm(true)}>{t("Clear queue")}</Button>}
        <Button variant="quiet" onClick={closeWorktreeDialog}>{pair || busy ? t("Close") : t("Cancel")}</Button>
        {!pair && <Button variant="primary" disabled={busy || !a.trim() || !b.trim() || !options.some(o => o.id === model)}
          onClick={() => void runQueue(project, { tasks: [a.trim(), b.trim()], model })}>{t("Start queue")}</Button>}
        {pair && !active && pending && <Button variant="primary" disabled={busy}
          onClick={() => void runQueue(project, interrupted ? "after-stop" : "next", pair.id)}>{interrupted ? t("Start B only") : t("Continue queue")}</Button>}
        {pair && !active && !pending && <Button disabled={busy} onClick={() => void runQueue(project, "inspect", pair.id)}>{t("Refresh")}</Button>}
      </>}
    >
      <div className="grid gap-3">
        {error && <Notice>{error}</Notice>}
        {pair ? <>
          {pair.tasks.map((_, n) => <TaskRow key={n} pair={pair} row={rows?.[n]} n={n} />)}
          {pending && !busy && <p className="text-caption text-muted">{t("Unsent work stays on this Mac. After restarting, return here to continue the queue.")}</p>}
        </> : <>
          <label className="text-[13px] font-medium">{t("Agent A")}<TextArea className="mt-1" rows={3} value={a} disabled={busy} onChange={e => setA(e.target.value)} /></label>
          <label className="text-[13px] font-medium">{t("Agent B")}<TextArea className="mt-1" rows={3} value={b} disabled={busy} onChange={e => setB(e.target.value)} /></label>
          {options.length ? <Select label={t("Local model")} wide value={model} options={options} disabled={busy} onChange={setSelected} /> :
            <Notice tone="plain">{t("Choose a local model installed on this Mac.")}</Notice>}
        </>}
      </div>
    </Dialog>
  );
}

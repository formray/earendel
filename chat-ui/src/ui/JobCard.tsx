import { useEffect, useState } from "react";
import { Check, ChevronRight, CircleDot, CircleStop, ExternalLink, FileDiff, FolderGit2, ListChecks, Play, TerminalSquare, Undo2, X } from "lucide-react";
import type { DeliveredRun, FileChange, Job, JobStep } from "@/contract";
import { runCommand } from "@/frame/shell";
import { deliveredPageId, openDeliveredPage } from "@/state/answerLinks";
import { commandStatus } from "@/state/commandStatus";
import { splitReport } from "@/state/report";
import { foldRepeats } from "@/state/steps";
import { plural, useLang, useT } from "@/i18n/i18n";
import { jobPhaseLabel } from "@/state/blocks";
import { chatProject, projectIdOfDir, useJobProjectName } from "@/state/projects";
import { currentRoute } from "@/state/route";
import { jobErrorText } from "@/state/restart";
import { errorText, toast, useStore } from "@/state/store";
import { supports } from "@/state/supports";
import { useIdleComposer } from "@/state/idleComposer";
import { FALLBACK_SLOTS } from "@/modelSlots";
import { useViewMode } from "@/state/viewMode";
import { ApprovalList } from "./ApprovalCard";
import { useDiffView, useTranscript, type DiffView } from "./appearance";
import { Button, cx, duration, Spinner, useNow } from "./common";
import { FileCard } from "./FileCard";
import { Thinking } from "./Thinking";
import { CodeBlock, Markdown } from "./Markdown";

/** A project job inside the answer (inventory 5.2–5.5): live line, grouped steps, changes, delivery. */
export function JobCard({ jobId, approvals, files, pinned = false, answerRunning = false, answerError }: {
  jobId: string; approvals: string[]; files: string[]; pinned?: boolean; answerRunning?: boolean; answerError?: string | null;
}) {
  const job = useStore((s) => s.conv?.jobs[jobId] ?? s.app.jobs[jobId]);
  const t = useT();
  const projectName = useJobProjectName(job);
  if (!job) return <div className="my-2 h-16 animate-pulse rounded-xl bg-panel" aria-label={t("Loading the job")} />;
  const live = job.status === "running" || job.status === "stopping";
  const deliveredIds = new Set(job.delivery?.files.map((f) => f.attachment_id) ?? []);
  const extraFiles = files.filter((f) => !deliveredIds.has(f));
  return (
    <section aria-label={t("Project {name}", { name: projectName })} className="my-2 overflow-hidden rounded-xl border border-line bg-raised">
      {live && pinned ? (
        <div className="flex items-center gap-2 px-3 py-2">
          <FolderGit2 size={15} className="shrink-0 text-muted" aria-hidden />
          <span className="truncate text-[13.5px] font-medium" title={projectName}>{projectName}</span>
        </div>
      ) : <Header job={job} live={live} name={projectName} />}
      <div className="px-3 pb-2">
        {live && <ChecksLine job={job} />}
        {job.status === "running" && <RestartPermission key={job.id} job={job} />}
        {!job.delivery && (
          <>
            <Steps steps={job.steps} live={live} />
            <ChangesFor changes={job.changes} undoJob={live ? undefined : job.id} />
          </>
        )}
        <ApprovalList ids={approvals} />
        {job.delivery && <DeliveryView job={job} answerRunning={answerRunning} />}
        {/* A failed answer already explains its own error and offers Retry. Keep distinct project diagnostics. */}
        {!job.delivery && job.error && job.status !== "stopped" && job.error.trim() !== answerError?.trim() && <p className="my-1 text-[13px] text-bad">{jobErrorText(job.error, t)}</p>}
        {!pinned && !job.delivery && !job.undone && (job.status === "failed" || job.status === "stopped") && <ResumeJob key={job.id} job={job} />}
        {extraFiles.length > 0 && (
          <div className="mt-1 flex flex-wrap gap-2">
            {extraFiles.map((f) => (
              <FileCard key={f} id={f} provisional={answerRunning} />
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

/** The host saves a one-time grant for this exact job. A draft, a new tab or
 * a subsequent job must never inherit it. */
function RestartPermission({ job }: { job: Job }) {
  const t = useT();
  const api = useStore((s) => s.api);
  const local = useStore((s) => {
    const conv = s.conv?.conversation;
    const message = s.conv?.messages[job.message_id];
    return !!conv?.project && !conv.temporary && !conv.archived && conv.id === job.conversation_id &&
      conv.current_message_id === job.message_id && FALLBACK_SLOTS.some((slot) => slot.id === message?.model);
  });
  const [enabled, setEnabled] = useState<boolean | undefined>(undefined);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!local || !api?.jobRestart) return;
    let active = true;
    const refresh = () => {
      if (!saving) void api.jobRestart(job.id).then((value) => {
        if (active) setEnabled(value.enabled);
      }).catch(() => { if (active) setEnabled(undefined); });
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => { active = false; window.removeEventListener("focus", refresh); };
  }, [api, job.id, local, saving]);
  if (!local || !api || enabled === undefined) return null;
  const choose = async (on: boolean) => {
    setSaving(true);
    try {
      setEnabled((await api.jobRestart(job.id, on)).enabled);
    } catch (error) {
      toast(errorText(error));
    } finally {
      setSaving(false);
    }
  };
  return <label className="my-1 flex w-fit items-center gap-2 text-[12.5px] text-muted"
    title={t("Only this job. Stop cancels recovery. Changed files and uncertain actions require review.")}>
    <input className="size-3.5 accent-accent" type="checkbox" checked={enabled} disabled={saving}
      onChange={(e) => { void choose(e.target.checked); }} />
    {t("Resume once after an unexpected restart")}
  </label>;
}

/** Resume only the last job in the current leaf. A sibling, a project move or a stale card
 * must never turn this into a fresh request elsewhere. The host checks the binding again. */
function ResumeJob({ job }: { job: Job }) {
  const t = useT();
  const [submitted, setSubmitted] = useState(false);
  const sender = useIdleComposer((s) => s.sender);
  const eligible = (s: ReturnType<typeof useStore.getState>) => {
    const conv = s.conv;
    const message = conv?.messages[job.message_id];
    if (!conv || !message || s.activeId !== job.conversation_id || conv.conversation.id !== job.conversation_id ||
        conv.conversation.current_message_id !== message.id || conv.jobs[job.id] !== job ||
        !conv.conversation.project || chatProject(conv.conversation) !== projectIdOfDir(job.project_dir)) return false;
    const last = message.parts.findLast((p) => p.type === "job");
    if (last?.type !== "job" || last.job_id !== job.id || Object.values(conv.messages).some((m) => m.parent_id === message.id)) return false;
    const chat = conv.conversation;
    if (!chat.model?.startsWith("cloud/") && !message.model?.startsWith("cloud/") && !/\bcloud_/.test(job.error ?? "")) return true;

    // Recovery is local only. Start a fresh cloud job only when the original
    // request can be sent intact. The host asks for project consent again.
    if (!supports(s.system?.protocol, "project_job") || chat.archived || chat.temporary ||
        job.status !== "failed" || job.changes.length || job.updates?.length || chat.model !== message.model ||
        !chat.model?.startsWith("cloud/") || !s.models?.models.some((m) => m.id === chat.model && m.cloud && m.available)) return false;
    const question = message.parent_id && conv.messages[message.parent_id];
    if (!question || question.conversation_id !== chat.id || question.role !== "user" || question.status !== "complete" ||
        question.attachments.length || question.references?.length || question.skills?.length || question.parts.length !== 1) return false;
    const part = question.parts[0];
    return part?.type === "text" && part.text.trim() ? part.text : false;
  };
  const allowed = useStore(eligible);
  const model = useStore((s) => s.models?.models.find((m) => m.id === s.conv?.conversation.model)?.name);
  if (!allowed || sender?.id !== job.conversation_id || submitted) return null;
  const cloud = typeof allowed === "string";
  const label = cloud ? t("Retry with {model}", { model: model ?? "" }) : t("Resume the interrupted project job");
  const resume = async () => {
    if (currentRoute() !== sender.id || useIdleComposer.getState().sender !== sender || eligible(useStore.getState()) !== allowed) return;
    setSubmitted(true);
    try {
      await sender.send(cloud ? allowed : label, job.message_id, cloud);
    } catch (error) {
      setSubmitted(false);
      toast(errorText(error));
    }
  };
  return <Button variant="quiet" size="xs" className="mt-1" onClick={resume}><Play size={12} />{label}</Button>;
}

function Header({ job, live, name }: { job: Job; live: boolean; name: string }) {
  const t = useT();
  const now = useNow(live);
  const end = job.finished_at ?? now;
  const pr = job.progress;
  const phase = jobPhaseLabel(job);
  // An undone job's files are back as before it: that wins over how it ended (0.5's Activity, C1).
  const undone = !live && job.undone === true;
  // A job that stopped at a limit delivered its files as they were: it says it stopped, and at which
  // limit, never «Delivered» with a tick as a finished one (study 2026-12-09, delost point 6).
  const limit = job.status === "delivered" ? job.delivery?.limit : undefined;
  const status = undone
    ? t("Undone")
    : limit ? t(limitLabel(limit))
    : job.status === "delivered" ? t("Delivered") : job.status === "stopped" ? t("Stopped") : job.status === "failed" ? t("Failed") : job.status === "stopping" ? t("Stopping") : t(phase);
  return (
    <div className="flex items-center gap-2 px-3 py-2">
      {live ? (
        <Spinner className="text-accent" />
      ) : undone ? (
        <Undo2 size={15} className="text-muted" aria-hidden />
      ) : limit ? (
        <CircleStop size={15} className="text-warn" aria-hidden />
      ) : job.status === "delivered" ? (
        <Check size={15} className="text-ok" />
      ) : job.status === "stopped" ? (
        <CircleStop size={15} className="text-muted" aria-hidden />
      ) : (
        <X size={15} className="text-bad" />
      )}
      <FolderGit2 size={15} className="text-muted" />
      <span className="truncate text-[13.5px] font-medium" title={name}>
        {name}
      </span>
      <span className={cx("shrink-0 whitespace-nowrap text-[12.5px]", live ? "text-accent" : "text-muted")}>{status}</span>
      {live && pr?.round ? (
        <span className="text-[12px] text-faint">{pr.round_limit ? t("round {n} of {m}", { n: pr.round, m: pr.round_limit }) : t("round {n}", { n: pr.round })}</span>
      ) : null}
      {/* A narrow card gives way on the project's name (truncated), never on the time or the state (B5). */}
      <span className="ml-auto shrink-0 whitespace-nowrap font-mono text-[12px] tabular-nums text-faint">{duration(end - job.started_at)}</span>
    </div>
  );
}

/** The card's state for a job that stopped at `limit` (contract 1.58.0 `Delivery.limit`): the turn or time
 * limit by name, any other stop as stopped before finishing; the headline below says why. */
export function limitLabel(limit: string): string {
  return limit === "turn_limit" ? "Stopped at the turn limit" : limit === "time_limit" ? "Stopped at the time limit" : "Stopped before finishing";
}

/** The Advanced view's line while the job runs: how its checks went so far (today's activity stack). */
function ChecksLine({ job }: { job: Job }) {
  const t = useT();
  const advanced = useViewMode() === "advanced";
  const pr = job.progress;
  if (!advanced || !pr?.checks_completed) return null;
  return <p className="mb-1 text-[12px] text-muted">{t("Checks: {passed} passed, {failed} failed", { passed: pr.checks_passed ?? 0, failed: pr.checks_failed ?? 0 })}</p>;
}

const KIND_ICON = { command: TerminalSquare, check: ListChecks, tool: CircleDot, note: CircleDot, plan: CircleDot, thinking: CircleDot } as const;

function groupSteps(steps: JobStep[]) {
  const out: { kind: JobStep["kind"]; steps: JobStep[] }[] = [];
  for (const s of steps) {
    const last = out[out.length - 1];
    // Each turn's reasoning stands alone, between the steps it led to.
    if (last && last.kind === s.kind && s.kind !== "thinking") last.steps.push(s);
    else out.push({ kind: s.kind, steps: [s] });
  }
  return out;
}

function Steps({ steps, live }: { steps: JobStep[]; live: boolean }) {
  const lang = useLang();
  const look = useTranscript();
  const groups = groupSteps(steps);
  if (!groups.length) return null;
  return (
    <div className="mb-1">
      {groups.map((g, i) => {
        const last = g.steps[g.steps.length - 1]!;
        // The model's reasoning in this turn (B13), as an answer's: folded or open by Settings › Appearance › Transcript
        // view; a reasoning still marked running when the job has ended is over.
        if (g.kind === "thinking")
          return <Thinking key={`${last.seq}:${look.reasoningOpen}`} text={last.detail ?? last.title} ms={null} live={live && last.status === "running"} open={look.reasoningOpen} summary={last.title} />;
        const latest = live && i === groups.length - 1;
        const label =
          g.kind === "command"
            ? plural(lang, g.steps.length, "Ran 1 command", "Ran {n} commands")
            : g.kind === "check"
              ? plural(lang, g.steps.length, "Ran 1 check", "Ran {n} checks")
              : g.kind === "tool"
                ? plural(lang, g.steps.length, "Used 1 tool", "Used {n} tools")
                : last.title;
        return <StepGroup key={i} label={label} steps={g.steps} kind={g.kind} latest={latest} ended={!live} />;
      })}
    </div>
  );
}

function CommandExit({ code }: { code: number }) {
  const lang = useLang();
  return <span className={cx("shrink-0", code < 0 ? "text-warn" : code === 0 ? "text-ok" : "text-bad")}>{code < 0 ? commandStatus(lang, code) : `exit ${code}`}</span>;
}

function StepGroup({ label, steps, kind, latest, ended }: { label: string; steps: JobStep[]; kind: JobStep["kind"]; latest: boolean; ended: boolean }) {
  const [open, setOpen] = useState(false);
  const failed = steps.some((s) => s.status === "error");
  // Once the job has ended a note, a plan or a tool is done: a check or a cross, never the waiting dot.
  const Icon = ended && KIND_ICON[kind] === CircleDot ? (failed ? X : Check) : (KIND_ICON[kind] ?? CircleDot);
  const running = steps.some((s) => s.status === "running");
  const single = (kind === "note" || kind === "plan") && steps.length === 1 && !steps[0]!.detail;
  return (
    <div className="text-[12.5px]">
      <button
        type="button"
        disabled={single}
        onClick={() => setOpen(!open)}
        className={cx("flex w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left text-muted", !single && "hover:bg-panel")}
      >
        {running && latest ? <Spinner className="text-accent" /> : <Icon size={13} className={cx("shrink-0", failed ? "text-bad" : "text-faint")} />}
        <span className={cx("min-w-0 truncate", latest && "text-ink")}>{label}</span>
        {!single && <ChevronRight size={13} className={cx("ml-auto shrink-0 transition-transform", open && "rotate-90")} />}
      </button>
      {open && (
        <ul className="mt-0.5 mb-1 ml-5 space-y-1">
          {foldRepeats(steps).map(({ step: s, count }) => (
            <li key={s.seq} className="min-w-0">
              <div className="flex items-center gap-1.5">
                {s.status === "running" ? <Spinner /> : s.status === "ok" ? <Check size={12} className="text-ok" /> : <X size={12} className="text-bad" />}
                <span className={cx("min-w-0 truncate", s.kind === "command" || s.kind === "check" ? "font-mono text-[12px]" : "text-[12.5px]")}>{s.title}</span>
                {count > 1 && <span className="shrink-0 text-[11.5px] text-faint">×{count}</span>}
                {s.exit_code != null && <CommandExit code={s.exit_code} />}
              </div>
              {s.detail && <pre className="mt-0.5 max-h-40 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre-wrap">{s.detail}</pre>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** A file's lines added and removed: the host's count of the whole change (1.57.0), else its diff when the host
 *  kept it whole; undefined when neither is known (a diff cut for display counts only its part). */
function counts(c: { diff?: string | null; diff_truncated: boolean; plus?: number | null; minus?: number | null }) {
  if (c.plus != null && c.minus != null) return { add: c.plus, del: c.minus };
  return c.diff && !c.diff_truncated ? stat(c.diff) : undefined;
}

function stat(diff: string | null | undefined) {
  let add = 0,
    del = 0;
  for (const l of (diff ?? "").split("\n")) {
    if (l.startsWith("+") && !l.startsWith("+++")) add++;
    else if (l.startsWith("-") && !l.startsWith("---")) del++;
  }
  return { add, del };
}

/** Settings › Appearance › File diffs: a new choice draws the list again from its first state. */
function ChangesFor(p: { changes: FileChange[]; undoJob?: string }) {
  const view = useDiffView();
  return <Changes key={view} {...p} view={view} />;
}

/**
 * The files a job changed. `view` (File diffs): open shows the list and every diff, closed the list with each
 * file closed on its name, hidden only the files' names. `undoJob`: the ended job whose review «Review or
 * undo…» opens (today's changes card link, N7.5).
 */
function Changes({ changes, undoJob, view }: { changes: FileChange[]; undoJob?: string; view: DiffView }) {
  const lang = useLang();
  const t = useT();
  const [open, setOpen] = useState(view !== "hidden");
  // The files the person opened or closed against the view's first state: a file the running job changes
  // later starts as the view says.
  const [flipped, setFlipped] = useState<ReadonlySet<string>>(() => new Set());
  const diffs = view !== "hidden";
  const shown = (c: FileChange) => diffs && (view === "open" && !!c.diff) !== flipped.has(c.path);
  const toggle = (path: string) =>
    setFlipped((x) => {
      const next = new Set(x);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  if (!changes.length) return null;
  // The total only when every file's lines are known: never the part of a cut diff (rc.17 walk: «+12» for 45).
  const each = changes.map(counts);
  const total = each.every((x) => x !== undefined) ? each.reduce((acc, x) => ({ add: acc.add + x!.add, del: acc.del + x!.del }), { add: 0, del: 0 }) : undefined;
  return (
    <div className="mb-1 text-[12.5px]">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-1.5 rounded px-1 py-0.5 text-left text-muted hover:bg-panel">
        <FileDiff size={13} className="text-faint" />
        <span>{plural(lang, changes.length, "Changed 1 file", "Changed {n} files")}</span>
        {total && (
          <>
            <span className="font-mono text-[11.5px] text-ok">+{total.add}</span>
            <span className="font-mono text-[11.5px] text-bad">−{total.del}</span>
          </>
        )}
        <ChevronRight size={13} className={cx("ml-auto transition-transform", open && "rotate-90")} />
      </button>
      {undoJob && (
        <button type="button" onClick={() => runCommand("undo-job", undoJob)} className="ml-5 rounded px-1 py-0.5 text-[12px] text-accent hover:underline">
          {t("Review or undo…")}
        </button>
      )}
      {open && (
        <ul className="ml-5">
          {changes.map((c) => {
            const s = counts(c);
            return (
              <li key={c.path}>
                <button type="button" aria-expanded={diffs ? shown(c) : undefined} disabled={!diffs} className="flex w-full items-center gap-2 rounded px-1 py-0.5 text-left enabled:hover:bg-panel" onClick={() => toggle(c.path)}>
                  <span className={cx("w-14 shrink-0 text-[11.5px]", c.change === "added" ? "text-ok" : c.change === "deleted" ? "text-bad" : "text-muted")}>
                    {c.change === "added" ? t("added") : c.change === "deleted" ? t("deleted") : t("modified")}
                  </span>
                  <span className="min-w-0 truncate font-mono text-[12px]">{c.path}</span>
                  {s && (s.add > 0 || s.del > 0) && (
                    <span className="ml-auto shrink-0 font-mono text-[11.5px]">
                      <span className="text-ok">+{s.add}</span> <span className="text-bad">−{s.del}</span>
                    </span>
                  )}
                </button>
                {shown(c) && (
                  <div className="ml-1">
                    {c.diff ? <DiffBody diff={c.diff} /> : <p className="px-1 py-1 text-faint">{t("No diff for this file.")}</p>}
                    {c.diff_truncated && <p className="px-1 pb-1 text-[11.5px] text-faint">{t("The diff is cut here; the whole change is in the project.")}</p>}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/** The lines of a delivered program's output on the card's face before «Show all», as an open diff's. */
export const RUN_LINES = 14;

/**
 * What the delivered program printed when the job ran it, on the card's face (1.59.0, rc.18 gate: «mostrami
 * l'output» showed the table only inside «What Arc did»): the command as the details quote it, then its
 * output as printed (a table keeps its columns), the first lines and the rest on request.
 */
function RunOutput({ run }: { run: DeliveredRun }) {
  const t = useT();
  const [full, setFull] = useState(false);
  const lines = run.output.replace(/\s+$/, "").split("\n");
  const more = full ? 0 : lines.length - RUN_LINES;
  return (
    <figure aria-label={t("What the run printed")} className="mt-2">
      <pre className="max-h-96 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre">
        <span className="text-muted">$ {run.command}</span>
        {"\n"}
        {(more > 0 ? lines.slice(0, RUN_LINES) : lines).join("\n")}
      </pre>
      {more > 0 && (
        <button type="button" onClick={() => setFull(true)} className="px-1 pb-1 text-[12px] text-accent hover:underline">
          {t("Show all ({n} more lines)", { n: more })}
        </button>
      )}
    </figure>
  );
}

/** The runs after the last edit open on the card's face; past these, the rest fold under one row (1.61.0). */
export const RUNS_OPEN = 5;

/** One run after the last edit (1.61.0, G2): its command, how it ended and its last lines, as the host kept them. */
function RunAfterEdit({ run }: { run: DeliveredRun }) {
  const t = useT();
  const output = run.output.replace(/\s+$/, "");
  return (
    <figure aria-label={t("A run after the last change")} className="mt-1">
      <pre className="max-h-64 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre">
        <span className="text-muted">$ {run.command}</span>
        {run.exit_code != null && <span className="ml-2"><CommandExit code={run.exit_code} /></span>}
        {output && "\n"}
        {output}
      </pre>
    </figure>
  );
}

/**
 * Every distinct command the job ran after its last edit (1.61.0, founder 2026-12-10: «all runs open, at most
 * 5, as Hermes»), facts of what ran: the first five open, the rest under one closed row. A run the delivery
 * already quotes on the face (`run`) is not repeated.
 */
function RunsAfterEdit({ list }: { list: DeliveredRun[] }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const rest = list.slice(RUNS_OPEN);
  return (
    <div className="mt-2">
      {list.slice(0, RUNS_OPEN).map((r, i) => (
        <RunAfterEdit key={i} run={r} />
      ))}
      {rest.length > 0 && (
        <>
          <button
            type="button"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
            className="mt-1 flex items-center gap-1 rounded px-1 py-0.5 text-[12px] text-muted hover:bg-panel"
          >
            <ChevronRight size={13} className={cx("shrink-0 transition-transform", open && "rotate-90")} aria-hidden />
            {t("What ran: {n} more", { n: rest.length })}
          </button>
          {open && rest.map((r, i) => <RunAfterEdit key={`r${i}`} run={r} />)}
        </>
      )}
    </div>
  );
}

/** An open diff shows its first lines and the rest on request, as today's diff card (loader.js `COMPACT`). */
export const DIFF_LINES = 14;

function DiffBody({ diff }: { diff: string }) {
  const t = useT();
  const [full, setFull] = useState(false);
  const lines = diff.replace(/\n$/, "").split("\n");
  const more = full ? 0 : lines.length - DIFF_LINES;
  return (
    <>
      <CodeBlock code={more > 0 ? lines.slice(0, DIFF_LINES).join("\n") : diff} lang="diff" />
      {more > 0 && (
        <button type="button" onClick={() => setFull(true)} className="px-1 pb-1 text-[12px] text-accent hover:underline">
          {t("Show all ({n} more lines)", { n: more })}
        </button>
      )}
    </>
  );
}

/**
 * A finished job's report as 0.5's (developer_runtime/answer.rs `message`, founder 2026-11-30): on top only
 * the result in one or two sentences with «Open», the short facts, the files and «Review or undo…»; all the
 * rest in one closed row «What Arc did · N steps · time»: Arc's account, how to run it, the commands with
 * their output, the checks, the steps and the changes. The Detailed view shows the row open, as 0.5's did.
 */
function DeliveryView({ job, answerRunning }: { job: Job; answerRunning: boolean }) {
  const t = useT();
  const lang = useLang();
  const d = job.delivery!;
  const page = deliveredPageId(d.open_url) ?? undefined;
  const report = splitReport(d.summary);
  // 1.54.0: the host's own sentence leads, as 0.5's «Fatto. …»; Arc's words then wait whole in the row.
  const head = d.headline?.trim() || report.result;
  // A run-only job's headline carries Arc's answer whole (C4, as 0.5's `run_only_text`): not again in the row.
  const account = d.headline?.trim() ? (report.account && d.headline.includes(report.account) ? "" : report.account) : report.account !== report.result ? report.account : "";
  // Lines the headline already says (a run-only answer ending in a list) are not repeated as facts.
  const facts = report.facts.filter((f) => !d.headline?.includes(`- ${f}`));
  const failedChecks = d.checks.filter((c) => !c.ok);
  // The command facts can include earlier work unrelated to the runs visible after the last edit.
  // Name each nonzero status, and count only actual error exits in the summary.
  const quoted = d.run?.output.trim() ? d.run : undefined;
  const runs = d.runs?.filter((r) => r.command !== quoted?.command) ?? [];
  const visibleRuns = runs.slice(0, RUNS_OPEN);
  const failedCommands = d.commands.filter((c) => c.exit_code != null && c.exit_code > 0).length;
  const issues = d.commands.flatMap(({ command, exit_code }) => {
    if (exit_code == null || exit_code === 0 || visibleRuns.some((r) => r.command === command && r.exit_code === exit_code)) return [];
    return [{ command, code: exit_code }];
  });
  const steps = job.steps.filter((s) => s.kind !== "thinking").length; // the model's reasoning is not a step it took
  const took = job.finished_at != null ? duration(job.finished_at - job.started_at) : null;
  const title = [t("What Arc did"), steps > 0 ? plural(lang, steps, "1 step", "{n} steps") : null, took].filter(Boolean).join(" · ");
  const detailed = useTranscript().level === "detailed";
  const [open, setOpen] = useState<boolean | null>(null);
  const shown = open ?? detailed;
  return (
    <div className="mt-2 border-t border-line pt-2">
      {(head || page) && (
        <div className="flex flex-wrap items-baseline gap-x-2">
          {head && <Markdown text={head} page={page} />}
          {page && (
            <button
              type="button"
              aria-label={t("Open the delivered page")}
              // The host serves the page on a private port; it opens in the Browser panel (N7.5).
              onClick={() => void openDeliveredPage(page)}
              className="inline-flex items-center gap-1 text-[13px] text-accent hover:underline"
            >
              <ExternalLink size={13} aria-hidden />
              {t("Open")}
            </button>
          )}
        </div>
      )}
      {(facts.length > 0 || failedChecks.length > 0 || failedCommands > 0 || issues.length > 0) && (
        <ul className="mt-1 space-y-0.5 text-[12.5px] text-muted">
          {facts.map((f, i) => (
            <li key={`f${i}`} className="[&_p]:my-0">
              <Markdown text={f} page={page} />
            </li>
          ))}
          {failedChecks.map((c, i) => (
            <li key={`c${i}`} className="flex items-start gap-1.5 text-ink">
              <X size={13} className="mt-0.5 shrink-0 text-bad" />
              <span>
                {c.name}
                {c.detail && <span className="text-faint"> — {c.detail}</span>}
              </span>
            </li>
          ))}
          {failedCommands > 0 && (
            <li className="flex items-start gap-1.5 text-ink">
              <X size={13} className="mt-0.5 shrink-0 text-bad" />
              {plural(lang, failedCommands, "1 command ended with an error", "{n} commands ended with an error")}
            </li>
          )}
          {issues.map(({ command, code }, i) => (
            <li key={`status${i}`} className="flex items-center gap-2 font-mono text-[12px]">
              <span className="min-w-0 truncate" title={command}>{command}</span>
              <CommandExit code={code} />
            </li>
          ))}
        </ul>
      )}
      {quoted && <RunOutput run={quoted} />}
      {runs.length > 0 && <RunsAfterEdit list={runs} />}
      {d.files.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-2">
          {d.files.map((f) => (
            <FileCard key={f.attachment_id} id={f.attachment_id} given={f} provisional={answerRunning} />
          ))}
        </div>
      )}
      {job.changes.length > 0 && (
        <button type="button" onClick={() => runCommand("undo-job", job.id)} className="mt-1 rounded px-1 py-0.5 text-[12px] text-accent hover:underline">
          {t("Review or undo…")}
        </button>
      )}
      <div className="mt-1 text-[12.5px]">
        <button
          type="button"
          aria-expanded={shown}
          onClick={() => setOpen(!shown)}
          className="flex w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left text-muted hover:bg-panel"
        >
          <ListChecks size={13} className="shrink-0 text-faint" aria-hidden />
          <span className="min-w-0 truncate">{title}</span>
          <ChevronRight size={13} className={cx("ml-auto shrink-0 transition-transform", shown && "rotate-90")} aria-hidden />
        </button>
        {shown && (
          <div className="mt-1 ml-5 space-y-2">
            {account && <Markdown text={account} page={page} />}
            {d.how_to_run && (
              <div>
                <div className="text-[12px] font-medium text-muted">{t("How to run it")}</div>
                <Markdown text={d.how_to_run} page={page} />
              </div>
            )}
            {d.commands.length > 0 && (
              <div>
                <div className="text-[12px] font-medium text-muted">{plural(lang, d.commands.length, "What ran: 1 command", "What ran: {n} commands")}</div>
                <ul className="space-y-1">
                  {d.commands.map((c, i) => (
                    <li key={i}>
                      <div className="flex items-center gap-2 font-mono text-[12px]">
                        <span className="min-w-0 truncate">{c.command}</span>
                        {c.exit_code != null && <CommandExit code={c.exit_code} />}
                      </div>
                      {c.output_tail && <pre className="mt-0.5 max-h-40 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre-wrap">{c.output_tail}</pre>}
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {d.checks.length > 0 && (
              <ul className="space-y-0.5">
                {d.checks.map((c, i) => (
                  <li key={i} className="flex items-start gap-1.5">
                    {c.ok ? <Check size={13} className="mt-0.5 shrink-0 text-ok" /> : <X size={13} className="mt-0.5 shrink-0 text-bad" />}
                    <span>
                      {c.name}
                      {c.detail && <span className="text-faint"> — {c.detail}</span>}
                    </span>
                  </li>
                ))}
              </ul>
            )}
            <Steps steps={job.steps} live={false} />
            <ChangesFor changes={job.changes} />
          </div>
        )}
      </div>
    </div>
  );
}

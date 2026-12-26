import { useState } from "react";
import { CircleAlert, CircleCheck, Clock3, ChevronDown, Cloud, FileCode2, FolderOpen, Globe } from "lucide-react";
import { msg, plural, useLang, useT } from "@/i18n/i18n";
import { Button, cx, Spinner } from "@/kit";
import { openDeliveredPage } from "@/state/answerLinks";
import { assignmentName, type DelegatedTools, type Delegation } from "@/state/delegation";
import { useProjectName } from "@/state/projects";
import { useProposalOpener } from "@/state/idleComposer";
import type { AgentActivity, Assignment } from "@/workspace/api";
import { revealFile } from "@/workspace/files/selection";
import { stillHere } from "@/workspace/terminal/session";
import { AgentReply } from "./AgentReply";
import { duration, useNow } from "./common";
import { VerificationReceipt } from "./VerificationReceipt";
import { ServicePreview } from "./ServicePreview";

function stepLabel(t: ReturnType<typeof useT>, row: Assignment, revised: boolean) {
  if (row.status === "failed") return t("Failed");
  if (row.status === "interrupted") return t("Interrupted|assignment");
  if (row.status === "cancelled") return t("Cancelled");
  if (row.mode === "edit") {
    if (row.status === "running") return revised ? t("Correcting the copy") : t("Preparing changes in a copy");
    return revised ? t("Revised files delivered") : t("Proposed files delivered");
  }
  if (row.status === "running") return revised ? t("Reviewing the revision") : t("Reviewing the copy");
  if (row.verdict === "changes_requested") return t("Issues reported");
  if (row.verdict === "clear") return revised ? t("No issues reported on the revision") : t("No issues reported");
  if (row.verdict === "unknown") return t("Review inconclusive");
  return revised ? t("Second review completed") : t("Review completed");
}

export function stepSummary(t: ReturnType<typeof useT>, row: Assignment, revised: boolean, model?: string) {
  return `${assignmentName(row.agent, row.model ?? model)} · ${stepLabel(t, row, revised)}`;
}

// These are receipts, not an estimate of progress. Never expose a command,
// tool arguments or a provider's output, or reset the age on a successful poll.
const eventLabels: Record<AgentActivity["last_event"], string> = {
  started: msg("Agent started"),
  command_started: msg("Command started"),
  command_completed: msg("Command completed"),
  tool_started: msg("Tool call started"),
  tool_completed: msg("Tool call completed"),
  update: msg("Update received"),
  response: msg("Response received"),
  finished: msg("Agent finished"),
  error: msg("Agent reported an error"),
};

export function LastAgentEvent({ row, now }: { row: Assignment; now: number }) {
  const t = useT();
  const a = row.activity;
  if (row.status !== "running") return null;
  const valid = a && a.event_count > 0 && Number.isFinite(a.last_event_at) && a.last_event_at >= row.started_at;
  return <span className="block text-[12px] text-muted">
    {valid ? <>
      {a.last_event !== "update" && Object.hasOwn(eventLabels, a.last_event) && <>
        <span className={a.last_event === "error" ? "text-warn" : undefined}>{t(eventLabels[a.last_event])}</span>
        {" · "}
      </>}
      <span className="tabular-nums" aria-live="off">{t("Last update {time} ago", { time: duration(now - a.last_event_at) })}</span>
    </> : t("No agent updates yet.")}
  </span>;
}

function Step({ row, revised, model, waiting }: { row: Assignment; revised: boolean; model?: string; waiting?: boolean }) {
  const t = useT();
  const running = row.status === "running";
  const now = useNow(running && !waiting);
  const attention = row.status !== "completed" || row.verdict === "changes_requested" || row.verdict === "unknown";
  const Icon = running ? Clock3 : attention ? CircleAlert : CircleCheck;
  return <li data-delegation-step={running ? row.id : undefined} tabIndex={running ? -1 : undefined} aria-current={running ? "step" : undefined}
    className="focus-ring flex items-start gap-2 rounded-control leading-5">
    <span className={cx("mt-0.5 shrink-0", running ? "text-accent" : attention ? "text-warn" : "text-ok")}>
      <Icon aria-hidden size={15} />
    </span>
    <div className="min-w-0">
      <div className="flex flex-wrap items-baseline gap-x-3">
        <strong className={running ? "font-semibold" : "font-medium"}>{assignmentName(row.agent, row.model ?? model)}</strong>
        <span className={cx(!running && (attention ? "text-warn" : "text-muted"))}>{stepLabel(t, row, revised)}</span>
      </div>
      {running && !waiting && <LastAgentEvent row={row} now={now} />}
    </div>
    {((running && !waiting) || row.finished_at != null) && <span className="ml-auto shrink-0 text-[12px] text-muted tabular-nums">
      {duration((row.finished_at ?? now) - row.started_at)}
    </span>}
  </li>;
}

export function nextStep(t: ReturnType<typeof useT>, flow: Delegation) {
  const { active, plan, pending, revision, review, reviews, latest, stopped, missing, superseded } = flow;
  if (active) {
    const next = active.mode === "edit" && plan
      ? t("Next, {agent} will review the copy.", { agent: plan === "claude" ? "Claude Code" : "Grok" })
      : t("Arc is coordinating the work. Your files are unchanged.");
    return next + " " + t("You decide whether to apply the changes.");
  }
  if (latest.proposal?.state === "applied" && (flow.check?.status === "passed" || flow.check?.status === "unsupported")
    && latest.proposal.files.some(f => /\.html?$/i.test(f.path))) return t("Try the app in a temporary preview. Data saved there may not persist.");
  if (latest.proposal?.state === "applied") return flow.check?.status === "passed"
    ? t("Files saved. Try the result in the project.") : t("The files are in your project.");
  if (latest.proposal?.state === "undone") return t("The changes were undone.");
  if (stopped || missing) return t("Arc could not start the correction. Check the original review.");
  if (latest.status === "failed" && latest.mode === "edit") {
    if (latest.result === "no_proposal") return t("Codex returned no files. The project is unchanged.");
    if (latest.result === "proposal_limit") return t("The proposal exceeded 8 files or 96 KiB. Ask for a smaller change.");
    if (latest.result === "invalid_export") return t("Arc could not import a connector export. Check the file name, size and text format.");
    if (latest.result === "invalid_reply") return t("Codex did not return a usable change. Check the request and the file limits.");
  }
  if (latest.status !== "completed") return revision ? t("The correction stopped. Your files are unchanged.") : t("The task stopped. Your files are unchanged.");
  if (superseded) return t("Arc is sending the findings to Codex.");
  if (pending) return revision ? t("Arc is requesting a second review.") : t("Preparing the review…");
  if (reviews.some(r => r.verdict === "changes_requested")) {
    return revision ? t("Issues remain after the correction.") : t("Read the reported issues before deciding.");
  }
  if (((plan || latest.review_dispatch || flow.original.repair_state) && !review) || (review && review.status !== "completed")) return t("Review incomplete. Check the details before deciding.");
  if (reviews.some(r => r.verdict === "unknown" || !r.verdict)) return t("Read the review before deciding.");
  return t("Your files are unchanged. Review the proposal and decide whether to apply it.");
}

export function OpenDelivery({ flow, project, close }: { flow: Delegation; project: string; close?: () => void }) {
  const t = useT();
  const { latest: row, check } = flow;
  if (row.proposal?.state !== "applied" || check?.status === "running" || !row.proposal.files.length) return null;
  const files = row.proposal.files;
  const html = files.find(f => /^index\.html?$/i.test(f.path)) ?? files.find(f => /\.html?$/i.test(f.path));
  const preview = html && (check?.status === "passed" || check?.status === "unsupported");
  const current = () => stillHere(row.conversation_id, project);
  return <div className="flex flex-wrap gap-2">
    {preview && <Button variant="primary" size="sm" onClick={() => {
      if (!current()) return;
      close?.();
      void openDeliveredPage({ delegated: true, current, resolve: async () => row.id });
    }}><Globe size={14} aria-hidden />{t("Preview app")}</Button>}
    <Button size="sm" onClick={() => {
      if (!current()) return;
      close?.();
      revealFile((html ?? files[0]!).path);
    }}><FolderOpen size={14} aria-hidden />{t("Show files")}</Button>
  </div>;
}

export function ConnectorActivity({ tools }: { tools: DelegatedTools }) {
  const t = useT();
  const { available, calls } = tools;
  const [expanded, setExpanded] = useState(false);
  const lang = useLang();
  if (!available.length && !calls.length) return null;
  const label = t("Connector activity");
  const done = calls.length > 0 && calls.every(c => c.status === "ok");
  const used = [...new Set(calls.map(c => c.title))];
  const agents = [...new Set(calls.map(c => c.agent))];
  const unused = available.filter(title => !used.includes(title));
  return <div className="space-y-1.5 rounded-lg bg-accent-soft/45 px-2.5 py-2 text-[12.5px] [overflow-wrap:anywhere]">
    {done && <button type="button" className="focus-ring flex w-full flex-wrap items-center gap-x-2 gap-y-1 rounded-sm text-left"
      aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      <CircleCheck size={14} className="shrink-0 text-ok" aria-hidden/>
      <span className="font-medium">{agents.length === 1 && <>{agents[0]} → </>}<bdi>{used.join(", ")}</bdi></span>
      <span className="ml-auto text-muted">{plural(lang, calls.length, "1 successful call", "{n} successful calls")}</span>
      <ChevronDown size={14} className={cx("text-muted", expanded && "rotate-180")} aria-hidden />
    </button>}
    {!!unused.length && <div className="flex flex-wrap items-center gap-x-2">
      <span className="font-medium"><bdi>{unused.join(", ")}</bdi></span>
      <span className="text-muted">{t("Available to agents")} · {t("No calls recorded")}</span>
    </div>}
    {calls.findLast(c => c.sceneUnavailable !== undefined)?.sceneUnavailable &&
      <p className="text-warn" role="status">{t("Scene unavailable. Check Blender in Connectors and try again.")}</p>}
    {calls.length > 0 && (!done || expanded) && <ol aria-label={label} className="max-h-44 space-y-1.5 overflow-auto">
      {calls.slice().reverse().map(c => <li key={c.id} data-delegation-connector={c.status === "running" ? c.id : undefined}
        tabIndex={c.status === "running" ? -1 : undefined} className="focus-ring flex flex-wrap items-baseline gap-x-2 rounded-control">
        <span>{c.agent} → <bdi>{c.title}</bdi></span>
        <bdi className="text-muted">{c.tool}</bdi>
        <span className={cx("ml-auto", c.status === "ok" ? "text-ok" : c.status === "error" ? "text-warn" : "text-accent")}>
          {c.status === "ok" ? t("Succeeded") : c.status === "error" ? t("Failed") : tools.waiting ? t("Waiting for your permission") : t("Running")}
        </span>
      </li>)}
    </ol>}
  </div>;
}

export function DelegationCard({ flow, tools }: { flow: Delegation; tools: DelegatedTools }) {
  const t = useT();
  const lang = useLang();
  const name = useProjectName();
  const target = useProposalOpener(s => s.target);
  const shortcut = useProposalOpener(s => s.direct);
  const [shown, setShown] = useState<string>();
  const { original, earlier, revision, latest, reviews, check, changing } = flow;
  if (!target || target.id !== original.conversation_id) return null;
  const pending = latest.proposal?.state === "pending";
  const applied = latest.proposal?.state === "applied";
  const direct = pending && !changing && shortcut?.id === latest.id && shortcut.project === target.project &&
    shortcut.conversation === target.id ? shortcut : null;
  const files = latest.proposal?.files ?? [];
  const count = files.length;
  const page = files.some(f => /\.html?$/i.test(f.path));
  const reports = [...earlier, ...reviews].reverse().filter(r => r.status === "completed" && r.result.trim());
  const report = reports[0];
  const label = pending && !changing ? revision ? t("Review revised files") : t("Review and decide") : t("Open delegation");
  return <section aria-label={t("Delegation")} className="my-2 max-w-xl space-y-3 rounded-card border border-line bg-raised px-4 py-3 text-[13px] [overflow-wrap:anywhere]">
    <div className="flex flex-wrap items-center gap-2">
      <Cloud className="text-muted" size={16} aria-hidden />
      <h3 className="text-title font-semibold">{t("Cloud delegation")}</h3>
      {!!count && !flow.superseded && <span className="ml-auto text-[12px] text-muted">
        {revision ? t("Revision") + " · " : ""}{plural(lang, count, "1 file", "{n} files")}
      </span>}
    </div>
    <ol className="space-y-1.5">
      <Step row={original} revised={false} model={tools.model} waiting={tools.waiting} />
      {earlier.map(row => <Step key={row.id} row={row} revised={false} />)}
      {revision && <Step row={revision} revised model={tools.model} waiting={tools.waiting} />}
      {reviews.map(row => <Step key={row.id} row={row} revised={!!revision} waiting={tools.waiting} />)}
    </ol>
    <ConnectorActivity tools={tools} />
    <div className="space-y-1.5 border-t border-line/40 pt-2.5">
      {applied ? <>
        <p role="status" className="font-semibold">{t("Applied to {project}", { project: name(target.project) })}</p>
        <ul className="flex flex-wrap gap-x-3 gap-y-1 text-[12px] text-muted">
          {files.map(file => <li key={file.path} className="min-w-0">
            <button type="button" className="focus-ring max-w-full rounded-sm text-left font-mono hover:text-ink hover:underline"
              onClick={() => { if (stillHere(original.conversation_id, target.project)) revealFile(file.path); }}>
              <bdi>{file.path}</bdi>
            </button>
          </li>)}
        </ul>
        {check && <VerificationReceipt check={check} />}
        {page && (check?.status === "passed" || check?.status === "unsupported") && <p>{nextStep(t, flow)}</p>}
      </> : direct ? <>
        <p className="font-semibold">{t("Project {name}", { name: name(target.project) })}</p>
        <ul className="flex flex-wrap gap-x-4 gap-y-1 text-[12px]">
          {files.map(file => <li key={file.path} className="min-w-0">
            <bdi className="font-mono">{file.path}</bdi>
            <span className={file.before === null ? "ml-1.5 text-muted" : "ml-1.5 text-warn"}>{file.before === null ? t("New file") : t("Overwrite")}</span>
          </li>)}
        </ul>
        {direct.error && <p role="alert" className="text-warn">{t(direct.error)}</p>}
      </> : <p role="status" data-delegation-step={flow.pending && !flow.active ? latest.id : undefined}
        tabIndex={flow.pending && !flow.active ? -1 : undefined} className="focus-ring rounded-control">{nextStep(t, flow)}</p>}
    </div>
    <ServicePreview flow={flow} project={target.project} />
    <div className="flex flex-wrap items-center gap-2">
      <OpenDelivery flow={flow} project={target.project} />
      {direct && !direct.error && <Button variant="primary" size="sm" disabled={direct.busy} onClick={direct.apply}>
        {direct.busy && <Spinner />}{t("Apply to project")}
      </Button>}
      <Button size="sm" disabled={direct?.busy} variant={pending && !changing && (!direct || direct.error) ? "primary" : "plain"} onClick={() => target.show(original.id)}>
        <FileCode2 size={14} aria-hidden />{label}
      </Button>
      {report && <Button size="sm" variant="quiet" aria-expanded={shown === report.id}
        onClick={() => setShown(shown === report.id ? undefined : report.id)}>
        {shown === report.id ? t("Hide review") : t("Show review")}
      </Button>}
    </div>
    {report && shown === report.id && reports.map(r => <div key={r.id}>
      <strong className="mb-1 block font-medium">{stepSummary(t, r, r.source_id === revision?.id)}</strong>
      <AgentReply text={r.result} />
    </div>)}
  </section>;
}

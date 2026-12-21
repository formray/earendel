import { useEffect, useState, type ReactNode } from "react";
import type { Job, JobCommand } from "@/contract";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Dialog } from "@/kit";
import type { JobCardProps } from "@/pages/activity/JobList";
import { draftOf } from "@/state/drafts";
import { CheckDraft } from "@/state/checkDraft";
import { chatProject, projectIdOfDir } from "@/state/projects";
import { currentRoute } from "@/state/route";
import { useStore } from "@/state/store";
import { FLUSH_DRAFT_EVENT, isTemporary } from "@/state/temporary";
import { COMPOSE_EVENT } from "@/ui/Composer";

type Check = { profile: string; path: string; job: string; call: string; at: number };
type View = { save: Check; restore?: number } | "retry" | "history" | "forget";
const line = (check: Check) => [check.profile, check.path].filter(Boolean).join(" · ");
const same = (a: Check | undefined, b: Check) => a?.profile === b.profile && a.path === b.path;

// A profile and a relative file name are data for a new run_check, never a shell line.
// Apply the same restrictions to stored revisions as to live journal entries.
function valid(check: Check) {
  return check && typeof check.profile === "string" && /^[a-zA-Z][\w.-]{0,95}$/.test(check.profile)
    && typeof check.path === "string" && check.path.length <= 1024
    && (!check.path || check.path.split("/").every(p => p !== ".." && p.trim() && /^[\p{L}\p{N}_. -]+$/u.test(p)))
    && typeof check.job === "string" && !!check.job && typeof check.call === "string" && !!check.call
    && Number.isSafeInteger(check.at) && Number.isFinite(new Date(check.at).getTime());
}

function read(key: string): Check[] | null {
  try {
    const raw = localStorage.getItem(key);
    if (raw === null) return [];
    const checks: unknown = JSON.parse(raw);
    return Array.isArray(checks) && checks.every(valid) ? checks : null;
  } catch {
    return null;
  }
}

// An exit status of zero alone can mean that the test suite found no tests.
function succeeded(c: JobCommand) {
  return c.check_passed === true && !c.command && !c.running && !c.timed_out && !c.cancelled && c.exit_code === 0;
}

/** One active check shared by the project's saved chats, including its full revision history. */
export function ProjectCheck({ project, chat, source, children }: {
  project: string; chat: string; source?: Job; children: (action: JobCardProps["commandAction"]) => ReactNode;
}) {
  const t = useT();
  const lang = useLang();
  const key = "earendel.project-check.v1:" + project;
  const [history, setHistory] = useState(() => read(key));
  const [view, setView] = useState<View | null>(null);
  const [error, setError] = useState("");
  const active = history?.at(-1);
  const revision = (history?.length ?? 0) + 1;
  const proposal = view && typeof view === "object" ? view : null;
  const origin = (c: Check) => t("Job {job} · Step {call} · {date}", { job: c.job, call: c.call, date: new Date(c.at).toLocaleString(lang) });
  const draft = active ? t("Run only this run_check on the current project files. Report the result without editing files. Arguments: {args}", {
    args: JSON.stringify({ profile: active.profile, path: active.path }),
  }) : "";
  const close = () => {
    setError("");
    setView(null);
    setHistory(read(key));
  };
  const errorText = t("Could not read or save this project’s checks on this Mac.");
  const confirm = () => {
    const { activeId, conv } = useStore.getState();
    const current = conv?.conversation;
    if (!current || activeId !== chat || current.id !== chat || currentRoute() !== chat || isTemporary(current) || chatProject(current) !== project) return close();
    if (!history) return setError(errorText);
    const latest = read(key);
    if (!latest) return setError(errorText);
    if (JSON.stringify(history) !== JSON.stringify(latest)) return setError(t("The saved check changed. Close this window and review it again."));
    try {
      if (view === "forget") localStorage.removeItem(key);
      else if (proposal) localStorage.setItem(key, JSON.stringify([...history, proposal.save]));
      else if (view === "retry" && draft && active) {
        window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT));
        if (draftOf(chat)) return setError(t("Keep your current draft. Send or clear it before inserting the check."));
        window.dispatchEvent(new CheckDraft(COMPOSE_EVENT, draft, { chat, project, job: active.job, parent: current.current_message_id }));
      }
      close();
    } catch {
      setError(errorText);
    }
  };

  return (
    <>
      {source && <LearnedSuite key={source.id} source={source} project={project} chat={chat} />}
      {active && (
        <div className="space-y-1 rounded-xl border border-line bg-raised px-3 py-2 text-[12px]">
          <p className="font-semibold">{t("Project check · Revision {n}", { n: revision - 1 })}</p>
          <p className="font-mono [overflow-wrap:anywhere]">{line(active)}</p>
          <div className="flex flex-wrap gap-1">
            <Button onClick={() => setView("retry")}>{t("Prepare a retry…")}</Button>
            <Button variant="quiet" onClick={() => setView("history")}>{t("Revisions")}</Button>
          </div>
        </div>
      )}
      {children((job, c) => {
        if (job.conversation_id !== chat || job.undone || projectIdOfDir(job.project_dir) !== project || !succeeded(c)) return null;
        const check = { profile: c.profile ?? "", path: c.path ?? "", job: job.id, call: c.call_id, at: c.ended_at ?? job.started_at };
        if (!valid(check) || same(active, check)) return null;
        return (
          <button type="button" className="ml-[21px] text-[12px] text-accent hover:underline" onClick={() => setView({ save: check })}>
            {t("Save as project check…")}
          </button>
        );
      })}
      {view && (
        <Dialog
          tall title={view === "retry" ? t("Check the current files") : view === "history" ? t("Revisions") : view === "forget" ? t("Forget this project check?") : t("Review the project check")}
          description={project} onClose={close}
          footer={<>
            <Button variant="quiet" onClick={close}>{view === "history" ? t("Close") : t("Cancel")}</Button>
            {view !== "history" && <Button variant={view === "forget" ? "danger" : "primary"} onClick={confirm} disabled={!history || !!error}>
              {view === "retry" ? t("Insert draft") : view === "forget" ? t("Forget check") : t("Save revision {n}", { n: revision })}
            </Button>}
          </>}
        >
          <div className="space-y-3 text-[13px] [overflow-wrap:anywhere]">
            {view === "history" && history && <>
              {history.map((check, i) => (
                <div key={i} className="border-b border-line pb-2">
                  <p>{t("Revision {n}", { n: i + 1 })} · <code>{line(check)}</code></p>
                  <p className="text-muted">{origin(check)}</p>
                  {!same(active, check) && <Button variant="quiet" onClick={() => setView({ save: check, restore: i + 1 })}>{t("Restore revision {n}…", { n: i + 1 })}</Button>}
                </div>
              )).reverse()}
              <Button variant="quiet" onClick={() => setView("forget")}>{t("Forget check…")}</Button>
            </>}
            {proposal && <>
              <p>{origin(proposal.save)}</p>
              {proposal.restore && <p>{t("Restore revision {n} as a new revision.", { n: proposal.restore })}</p>}
              <div className="rounded-lg bg-panel px-3 py-2 font-mono">
                {active && <p className="text-bad">− {line(active)}</p>}
                <p className="text-ok">+ {line(proposal.save)}</p>
              </div>
              <p>{t("Save this check on this Mac for this project. Nothing runs automatically.")}</p>
            </>}
            {view === "retry" && active && <>
              <p className="text-muted">{origin(active)}</p>
              <p>{draft}</p>
              <p>{t("Send the draft unchanged to request a local project job with web search off. Editing the draft or reopening the chat makes it a regular message.")}</p>
            </>}
            {view === "forget" && <p>{t("This removes all saved revisions of this check from this Mac. Project files stay as they are.")}</p>}
            {(!history || error) && <p role="alert" className="text-bad">{error || errorText}</p>}
          </div>
        </Dialog>
      )}
    </>
  );
}

type Suite = { profile: string; path: string; first: string; job: string };
type Skill = { history: Suite[]; pending?: Suite; last?: { job: string; passed: boolean }; token: string };
type Review = { action: string; suite: Suite };
const suiteLine = (s: Suite) => [s.profile, s.path].filter(Boolean).join(" · ");

// The host selects the suite from actual test reports. A mutation refers only to
// a reviewed snapshot and revision number. The job still owns every execution.
function LearnedSuite({ source, project, chat }: { source: Job; project: string; chat: string }) {
  const t = useT();
  const api = useStore(s => s.api);
  const [page, setPage] = useState<{ route: string; skill: Skill }>();
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const readError = t("Could not read or save this project’s checks on this Mac.");
  useEffect(() => {
    if (!api?.host) return;
    let live = true;
    const load = async () => {
      const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(source.project_dir));
      const route = "/memory/skills/checks/project/" + Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
      if (!live) return;
      const skill = await api.host().request<Skill>("GET", route);
      if (live && skill) setPage({ route, skill });
    };
    void load().catch(() => { if (live) setError(readError); });
    return () => { live = false; };
  }, [api, source.project_dir, readError]);

  if (!page || !api) return error ? <p role="alert">{error}</p> : null;
  const { route, skill } = page;
  const { history, pending, last } = skill;
  const active = history.at(-1);
  if (!active && !pending) return null;
  const open = (action: string, suite: Suite) => { setError(""); setReview({ action, suite }); };
  const draft = review?.action === "verify" ? t("Run only this run_check on the current project files. Report the result without editing files. Arguments: {args}", {
    args: JSON.stringify({ profile: review.suite.profile, path: review.suite.path }),
  }) : "";
  const apply = async () => {
    if (!review || busy) return;
    const { activeId, conv } = useStore.getState();
    const current = conv?.conversation;
    if (!current || activeId !== chat || current.id !== chat || currentRoute() !== chat || isTemporary(current)
      || !current.personal_memory || current.archived || chatProject(current) !== project) return setReview(null);
    setBusy(true);
    try {
      if (draft) {
        window.dispatchEvent(new Event(FLUSH_DRAFT_EVENT));
        if (draftOf(chat)) return setError(t("Keep your current draft. Send or clear it before inserting the check."));
        window.dispatchEvent(new CheckDraft(COMPOSE_EVENT, draft, { chat, project, job: review.suite.job, parent: current.current_message_id }));
      } else {
        const updated = await api.host().request<Skill>("POST", route + "/" + skill.token + "/" + review.action);
        setPage({ route, skill: updated });
      }
      setReview(null);
    } catch {
      setError(t("Reopen Arc’s commands to review the latest test results."));
    } finally { setBusy(false); }
  };
  return <div className="space-y-2 rounded-xl border border-line bg-raised px-3 py-2 text-[12px] [overflow-wrap:anywhere]">
    {active && <>
      <p className="font-semibold">{t("Automatic test suite · Revision {n}", { n: history.length })}</p>
      <code>{suiteLine(active)}</code>
      {last && <p className={last.passed ? "text-ok" : "text-bad"}>{last.passed ? t("Last run passed · {job}", { job: last.job }) : t("Last run did not pass · {job}", { job: last.job })}</p>}
      <div className="flex flex-wrap gap-1">
        <Button onClick={() => open("verify", active)}>{t("Prepare verification…")}</Button>
        {history.map((item, i) => suiteLine(item) !== suiteLine(active) &&
          <Button key={i} variant="quiet" onClick={() => open("restore-" + (i + 1), item)}>{t("Restore revision {n}…", { n: i + 1 })}</Button>)}
        <Button variant="quiet" onClick={() => open("forget", active)}>{t("Forget suite…")}</Button>
      </div>
    </>}
    {pending && <>
      <p className="font-semibold">{t("Suggested test suite")}</p>
      <code>{suiteLine(pending)}</code>
      <p>{pending.job === pending.first ? t("Passed once. Repeat in another job before enabling.") : t("Passed in two separate jobs.")}</p>
      <div className="flex flex-wrap gap-1">
        {pending.job === pending.first
          ? <Button onClick={() => open("verify", pending)}>{t("Prepare verification…")}</Button>
          : <Button onClick={() => open("approve", pending)}>{t("Review and enable…")}</Button>}
        <Button variant="quiet" onClick={() => open("dismiss", pending)}>{t("Dismiss suggestion…")}</Button>
      </div>
    </>}
    {review && <Dialog title={t("Review the project check")} description={project} onClose={() => { if (!busy) setReview(null); }}
      footer={<>
        <Button variant="quiet" disabled={busy} onClick={() => setReview(null)}>{t("Cancel")}</Button>
        <Button variant="primary" disabled={busy || !!error} onClick={apply}>{draft ? t("Insert draft") : review.action === "forget" ? t("Forget suite")
          : review.action === "dismiss" ? t("Dismiss suggestion") : t("Enable automatic checks")}</Button>
      </>}>
      <div className="space-y-2 [overflow-wrap:anywhere]">
        {active && (review.action === "approve" || review.action.startsWith("restore-")) && <p className="text-bad">− {suiteLine(active)}</p>}
        <code>{suiteLine(review.suite)}</code>
        <p>{t("Passed in job {job}", { job: review.suite.first })}</p>
        {review.suite.job !== review.suite.first && <p>{t("Passed in job {job}", { job: review.suite.job })}</p>}
        {draft ? <><p>{draft}</p><p>{t("Send the draft unchanged to request a local project job with web search off. Editing the draft or reopening the chat makes it a regular message.")}</p></>
          : review.action === "forget" ? <p>{t("This removes all saved revisions of this check from this Mac. Project files stay as they are.")}</p>
          : review.action === "dismiss" ? <p>{t("Dismiss suggestion")}</p>
          : <p>{t("After changes in this project, Earendel will automatically run this suite at the end of local jobs with memory on. Tests can execute project code under your terminal settings. No test starts now.")}</p>}
        {error && <p role="alert" className="text-bad">{error}</p>}
      </div>
    </Dialog>}
  </div>;
}

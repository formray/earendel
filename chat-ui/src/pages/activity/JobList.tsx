import { useEffect, useState, type ReactNode } from "react";
import { Check, ChevronRight, CircleCheck, CircleDashed, CircleStop, CircleX, Dot, OctagonX, Square, Undo2, X } from "lucide-react";
import type { Job, JobCommand, JobCommandOutput, JobCommands, JobStep } from "@/contract";
import { useLang, useT } from "@/i18n/i18n";
import { commandStatus } from "@/state/commandStatus";
import { jobErrorText } from "@/state/restart";
import { api } from "@/state/store";
import { Button, cx, Spinner, Tip } from "@/kit";
import { when } from "../routines/model";
import type { AgentRow } from "../agents/api";
import { AgentRowView } from "../agents/AgentRowView";
import { ActionLog } from "./ActionLog";
import { foldNotes, foldSteps, type Step } from "./steps";
import { changeLine, duration, stateLabel, stateOf, type ActivityState } from "./model";

const MARKS: Record<ActivityState, typeof CircleDashed> = { running: CircleDashed, done: CircleCheck, stopped: CircleStop, failed: OctagonX, undone: Undo2 };
const TINTS: Record<ActivityState, string> = { running: "text-accent", done: "text-ok", stopped: "text-muted", failed: "text-bad", undone: "text-muted" };

/** How often a running job's command list is read again while its card is open. */
export const COMMANDS_POLL_MS = 2000;
/** The bytes of a command's saved output shown: the end, where the result is. */
export const OUTPUT_TAIL = 16384;

/**
 * `regular`: the activity page's cards, always open. `compact`: a 320 px side panel or the terminal's
 * tab; a card opens to its steps on request, a running one starts open.
 */
export type Density = "regular" | "compact";

/**
 * `delivery`: the commands the delivery lists, with their output's end (today's page). `all`: every
 * command Arc ran in the job, with its exit and its saved output (contract 1.8.0); the delivery's
 * when the host gives none.
 */
export type CommandsView = "delivery" | "all";

export type JobCardProps = {
  job: Job;
  /** The card's title: the chat's title across chats, the person's request within one chat. */
  heading: string;
  /** Milliseconds, as the host counts: a running job's time runs up to it. */
  now: number;
  density?: Density;
  commands?: CommandsView;
  commandAction?: (job: Job, command: JobCommand) => ReactNode;
  /** The helpers working under the job (agent tree), each with its own Stop. */
  helpers?: AgentRow[];
  /** Conversation and helper ids whose Stop was sent and not yet seen. */
  halting?: ReadonlySet<string>;
  /** «Open the chat», when the list spans chats. */
  onOpen?: () => void;
  /** Stop asked for this job's work; the caller confirms and sends it. */
  onStop?: () => void;
  onStopHelper?: (helper: string) => void;
};

/**
 * Arc's work as a list of journals (TerminalPage.swift `jobCard`), running jobs first, then newest
 * first. A pure view over the jobs the caller has: the activity page reads them from `GET /jobs`, the
 * side panel and the terminal's «Arc's commands» from the chat's stream. Stop is an event: the
 * caller asks «Stop this work of Arc?» and sends it.
 */
export function JobList({
  jobs,
  heading,
  helpers,
  onStop,
  onOpen,
  ...card
}: Omit<JobCardProps, "job" | "heading" | "helpers" | "onStop" | "onOpen"> & {
  jobs: Job[];
  heading: (job: Job) => string;
  /** The helpers under each job, when the caller has them. */
  helpers?: (job: Job) => AgentRow[];
  onStop?: (job: Job) => void;
  onOpen?: (job: Job) => void;
}) {
  const running = (j: Job) => stateOf(j) === "running";
  const ordered = [...jobs].sort((a, b) => Number(running(b)) - Number(running(a)) || b.started_at - a.started_at);
  return (
    <div className={card.density === "compact" ? "space-y-1.5" : "space-y-3"}>
      {ordered.map((j) => (
        <JobCard key={j.id} {...card} job={j} heading={heading(j)} helpers={helpers?.(j)} onStop={onStop && (() => onStop(j))} onOpen={onOpen && (() => onOpen(j))} />
      ))}
    </div>
  );
}

export function JobCard({ job, heading: title, now, density = "regular", commands = "delivery", commandAction, helpers = [], halting = new Set(), onOpen, onStop, onStopHelper }: JobCardProps) {
  const t = useT();
  const lang = useLang();
  const compact = density === "compact";
  const state = stateOf(job);
  const [open, setOpen] = useState(!compact || state === "running");
  const Mark = MARKS[state];
  const heading = title || t("Work without a request");
  const meta = [t(stateLabel(state)), when(lang, Math.floor(job.started_at / 1000)), duration(job, now), helpers.length ? t(helpers.length === 1 ? "1 helper" : "{n} helpers", { n: helpers.length }) : "", changeLine(lang, job.changes)].filter(Boolean).join(" · ");
  const delivered = foldSteps(lang, job.delivery?.commands ?? []);
  const checks = job.delivery?.checks ?? [];
  const last = job.steps.at(-1);
  const head = (
    <>
      <Mark size={compact ? 14 : 16} aria-label={t(stateLabel(state))} className={cx("mt-0.5 shrink-0", TINTS[state], state === "running" && "arc-spin")} />
      <span className="min-w-0 flex-1">
        <span className={cx("block truncate font-semibold", compact ? "text-[12.5px]" : "text-[13.5px]")} title={heading}>
          {heading}
        </span>
        <span className={cx("mt-0.5 block text-muted", compact ? "text-[11.5px]" : "text-[12px]")}>{meta}</span>
      </span>
    </>
  );
  return (
    <div role="group" aria-label={`${heading}. ${meta}${state === "running" && last ? `. ${last.title}` : ""}`} className={cx("rounded-xl border border-line bg-raised", compact ? "px-3 py-2" : "px-4 py-3")}>
      <div className={cx("flex items-start", compact ? "gap-2" : "gap-2.5")}>
        {compact ? (
          <button type="button" aria-expanded={open} aria-label={t("Show the steps of: {what}", { what: heading })} onClick={() => setOpen((o) => !o)} className="flex min-w-0 flex-1 items-start gap-2 text-left">
            {head}
            <ChevronRight size={13} aria-hidden className={cx("mt-0.5 shrink-0 text-faint transition-transform", open && "rotate-90")} />
          </button>
        ) : (
          <div className="flex min-w-0 flex-1 items-start gap-2.5">{head}</div>
        )}
        {onOpen && (
          <Button variant="quiet" onClick={onOpen} className="shrink-0">
            {t("Open the chat")}
          </Button>
        )}
        {state === "running" && onStop && <StopButton label={heading} compact={compact} halting={halting.has(job.conversation_id) || job.status === "stopping"} onStop={onStop} />}
      </div>
      {open && (state === "running" || job.steps.length > 0 || delivered.length > 0 || checks.length > 0 || job.error || commands === "all" || job.message_id?.trim()) && (
        <ul className={cx("mt-2 space-y-1", compact ? "pl-[22px]" : "pl-[26px]")}>
          {foldNotes(job.steps).map(({ step, times }) => (
            <StepRow key={step.seq} step={step} times={times} />
          ))}
          {state === "running" && last?.status !== "running" && (
            <li className="flex items-center gap-2 text-[12.5px] text-muted">
              <Spinner />
              {t("Thinking…")}
            </li>
          )}
          {commands === "all" ? <AllCommands job={job} fallback={delivered} commandAction={commandAction} /> : delivered.map((step, i) => <DeliveredStep key={i} step={step} />)}
          {checks.map((c, i) => (
            <li key={i} className="flex items-start gap-2 text-[12.5px]">
              {c.ok ? <CircleCheck size={13} aria-label={t("Passed")} className="mt-0.5 shrink-0 text-ok" /> : <CircleX size={13} aria-label={t("Did not pass")} className="mt-0.5 shrink-0 text-bad" />}
              <span className="min-w-0">
                {c.name}
                {c.detail && <span className="block truncate text-[12px] text-muted">{c.detail}</span>}
              </span>
            </li>
          ))}
          {job.error && <li className="text-[12.5px] text-bad">{jobErrorText(job.error, t)}</li>}
          {job.message_id?.trim() && <ActionLog key={`${job.id}:${job.message_id}`} messageId={job.message_id} />}
        </ul>
      )}
      {helpers.length > 0 && (
        <ul aria-label={t("Helpers of {role}", { role: "Arc" })} className={cx("mt-1 border-t border-line", compact ? "-mx-3 -mb-2" : "-mx-4 -mb-3")}>
          {helpers.map((h) => (
            <li key={h.id}>
              <AgentRowView row={h} child stopping={halting.has(h.id)} onStop={() => onStopHelper?.(h.id)} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function StopButton({ label, halting, onStop, compact }: { label: string; halting: boolean; onStop: () => void; compact?: boolean }) {
  const t = useT();
  if (halting) return <span className="shrink-0 text-[12px] text-muted">{t("Stopping…")}</span>;
  return (
    <Tip text={t("Stops Arc’s work in this chat")}>
      <Button aria-label={t("Stop {what}", { what: label })} size={compact ? "xs" : undefined} onClick={onStop} className="shrink-0">
        <Square size={compact ? 10 : 12} />
        {t("Stop")}
      </Button>
    </Tip>
  );
}

function StepRow({ step, times }: { step: JobStep; times: number }) {
  const lang = useLang();
  const t = useT();
  const Icon = step.status === "running" ? CircleDashed : step.status === "ok" ? CircleCheck : CircleX;
  const tint = step.status === "running" ? "text-accent arc-spin" : step.status === "ok" ? "text-ok" : "text-bad";
  const label = step.status === "running" ? t("In progress") : step.status === "ok" ? t("Done") : t("Did not succeed");
  return (
    <li className="flex items-start gap-2 text-[12.5px]">
      <Icon size={13} aria-label={label} className={cx("mt-0.5 shrink-0", tint)} />
      <span className="min-w-0">
        {times > 1 ? t("{text} ({n} times)", { text: step.title, n: times }) : step.title}
        {step.exit_code != null && step.exit_code !== 0 && <span className="text-muted"> · {commandStatus(lang, step.exit_code)}</span>}
        {step.detail && <span className="block truncate text-[12px] text-muted">{step.detail}</span>}
      </span>
    </li>
  );
}

/** A command the delivery lists, in plain words, with its command line and output's end on request. */
function DeliveredStep({ step }: { step: Step }) {
  const lang = useLang();
  const t = useT();
  const [open, setOpen] = useState(false);
  const { command, exit_code, output_tail } = step.command;
  const Icon = step.ok === true ? Check : step.ok === false ? X : Dot;
  return (
    <li className="text-[12.5px]">
      <div className="flex items-start gap-2">
        <Icon size={13} aria-hidden className={cx("mt-0.5 shrink-0", step.ok === true ? "text-ok" : step.ok === false ? "text-bad" : "text-muted")} />
        <span className="min-w-0 flex-1">{step.times > 1 ? t("{text} ({n} times)", { text: step.text, n: step.times }) : step.text}</span>
        <button type="button" aria-expanded={open} aria-label={t("Show the command of: {line}", { line: step.text })} onClick={() => setOpen((o) => !o)} className="shrink-0 text-[12px] text-accent hover:underline">
          {open ? t("hide command") : t("command")}
        </button>
      </div>
      {open && (
        <pre className="mt-1 ml-[21px] max-h-64 overflow-auto rounded-lg border border-line bg-panel px-3 py-2 font-mono text-[11.5px] whitespace-pre-wrap">
          {`$ ${command}${exit_code != null && exit_code !== 0 ? `  (${commandStatus(lang, exit_code)})` : ""}\n${output_tail?.trim() ? output_tail : t("No output.")}`}
        </pre>
      )}
    </li>
  );
}

/**
 * Every command Arc ran in the job (`GET /jobs/{id}/commands`), read when the card opens and again
 * while the job runs. A host that does not give them (an older host, a pruned journal) leaves the
 * delivery's commands.
 */
function AllCommands({ job, fallback, commandAction }: Pick<JobCardProps, "job" | "commandAction"> & { fallback: Step[] }) {
  const t = useT();
  const [commands, setCommands] = useState<JobCommand[] | null>(null);
  const live = stateOf(job) === "running";
  useEffect(() => {
    let on = true;
    const read = () =>
      api()
        .request<JobCommands>("GET", `/jobs/${encodeURIComponent(job.id)}/commands`)
        .then(
          (r) => on && setCommands(r.job_id === job.id ? r.commands : null),
          () => on && setCommands(null),
        );
    void read();
    const id = live ? setInterval(read, COMMANDS_POLL_MS) : undefined;
    return () => {
      on = false;
      clearInterval(id);
    };
  }, [job.id, live]);
  if (!commands?.length) return fallback.map((step, i) => <DeliveredStep key={i} step={step} />);
  return (
    <li>
      <ul aria-label={t("Arc’s commands")} className="space-y-1">
        {commands.map((c) => (
          <CommandRow key={c.call_id} job={job.id} command={c} action={commandAction?.(job, c)} />
        ))}
      </ul>
    </li>
  );
}

function CommandRow({ job, command: c, action }: { job: string; command: JobCommand; action?: ReactNode }) {
  const lang = useLang();
  const t = useT();
  const [open, setOpen] = useState(false);
  const [output, setOutput] = useState<JobCommandOutput | "failed" | null>(null);
  const line = c.command || t("Host check: {what}", { what: [c.profile, c.path].filter(Boolean).join(" · ") });
  const failed = c.timed_out || (!c.cancelled && c.exit_code != null && c.exit_code > 0);
  const stopped = c.cancelled || (c.exit_code != null && c.exit_code < 0);
  const Icon = c.running ? CircleDashed : failed ? X : stopped ? CircleStop : c.exit_code === 0 ? Check : Dot;
  const tint = c.running ? "text-accent arc-spin" : failed ? "text-bad" : stopped ? "text-warn" : c.exit_code === 0 ? "text-ok" : "text-muted";
  const note = c.running ? t("Running") : c.timed_out ? t("Timed out") : c.cancelled ? t("Stopped") : c.exit_code != null && c.exit_code !== 0 ? commandStatus(lang, c.exit_code) : "";
  const toggle = () => {
    setOpen((o) => !o);
    if (output === null && c.output_id)
      void api()
        .request<JobCommandOutput>("GET", `/jobs/${encodeURIComponent(job)}/commands/${encodeURIComponent(c.output_id)}/output?tail=${OUTPUT_TAIL}`)
        .then(setOutput, () => setOutput("failed"));
  };
  return (
    <li className="text-[12.5px]">
      <div className="flex items-start gap-2">
        <Icon size={13} aria-hidden className={cx("mt-0.5 shrink-0", tint)} />
        <span className="min-w-0 flex-1 font-mono text-[11.5px] [overflow-wrap:anywhere]">
          {line}
          {note && <span className="font-sans text-[12px] text-muted"> · {note}</span>}
        </span>
        {c.output_id && (
          <button type="button" aria-expanded={open} aria-label={t("Show the output of: {line}", { line })} onClick={toggle} className="shrink-0 text-[12px] text-accent hover:underline">
            {open ? t("hide output") : t("output")}
          </button>
        )}
      </div>
      {action}
      {open && (
        <div className="mt-1 ml-[21px]">
          {output === null ? (
            <p className="appear-late flex items-center gap-2 text-[12px] text-muted">
              <Spinner />
              {t("Loading…")}
            </p>
          ) : output === "failed" ? (
            <p className="text-[12px] text-muted">{t("The output could not be read.")}</p>
          ) : (
            <>
              {output.truncated && <p className="mb-1 text-[11.5px] text-muted">{t("Only the last part of a long output is shown.")}</p>}
              <pre className="max-h-64 overflow-auto rounded-lg border border-line bg-panel px-3 py-2 font-mono text-[11.5px] whitespace-pre-wrap">{output.text.trim() ? output.text : t("No output.")}</pre>
            </>
          )}
        </div>
      )}
    </li>
  );
}


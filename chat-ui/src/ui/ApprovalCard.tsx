import { useId, useState } from "react";
import { commandLine } from "@/state/command";
import { ArrowRight, ChevronDown, Cloud, CloudUpload, Folder, Plug, TriangleAlert, Check, ChevronRight, CircleHelp, ShieldAlert, TerminalSquare, X } from "lucide-react";
import type { Approval, ApprovalAnswer } from "@/contract";
import { newId } from "@/api/client";
import { useShallow } from "zustand/react/shallow";
import { useLang, useT } from "@/i18n/i18n";
import { memoryError } from "@/pages/memory/texts";
import { openPage } from "@/pages/route";
import { api, errorText, toast, useStore } from "@/state/store";
import { Button, cx, duration, useNow } from "./common";
import { consentCopy } from "./ApprovalCard.copy";
import "./ApprovalCard.css";

export function useApproval(id?: string): Approval | undefined {
  return useStore((s) => id ? s.conv?.approvals[id] ?? s.answered[id] ?? s.app.approvals[id] : undefined);
}

/** One `answer_id` per card for its life: a repeated click or a retry is the same answer (§4.2). */
const answerIds = new Map<string, string>();
async function send(a: Approval, answer: Omit<ApprovalAnswer, "answered_at">) {
  let answerId = answerIds.get(a.id);
  if (!answerId) answerIds.set(a.id, (answerId = newId()));
  try {
    const updated = await api().answer(a.id, { answer_id: answerId, ...answer });
    const st = useStore.getState();
    if (st.conv) useStore.setState({ conv: { ...st.conv, approvals: { ...st.conv.approvals, [a.id]: updated } } });
  } catch (e) {
    // A memory card is refused in the Memory page's words (a full memory, a host that could not save it).
    const lang = useStore.getState().settings?.language === "it" ? "it" : "en";
    toast(a.kind === "memory" ? memoryError(lang, e) : errorText(e));
  }
}

export function ApprovalCard({ id }: { id: string }) {
  const a = useApproval(id);
  const t = useT();
  if (!a) return <div className="my-1 text-[12.5px] text-faint">{t("A request is loading…")}</div>;
  return a.status === "pending" ? <PendingCard a={a} /> : <ResolvedLine a={a} />;
}

function PendingCard({ a }: { a: Approval }) {
  const t = useT();
  const now = useNow(true);
  const [busy, setBusy] = useState(false);
  const [text, setText] = useState("");
  const signIn = a.kind === "question" && a.reason === "browser_sign_in";
  const delegation = a.kind === "cloud_consent" && a.reason === "delegate_edit";
  const connector = a.kind === "cloud_consent" && a.reason === "delegate_connector";
  const left = a.expires_at - now;
  const act = async (answer: Omit<ApprovalAnswer, "answered_at">) => {
    setBusy(true);
    await send(a, answer);
    setBusy(false);
  };
  const script = connector && blenderScript(a.text ?? "");
  const compact = delegation && !!a.delegation;
  const consent = delegation || connector;
  const Icon = compact ? Cloud : a.kind === "command" ? TerminalSquare : a.kind === "question" ? CircleHelp : ShieldAlert;
  const title =
    script ? t("Run code in Blender?")
      : connector ? t("Allow this connector action once?")
      : compact ? t("Delegate in the cloud?")
      : delegation ? t("Delegate this edit to Codex in the cloud?")
      : a.kind === "command" ? t("Arc asks to run a command") : a.kind === "question" ? t("Arc asks you") : a.kind === "cloud_consent" ? t("Send this to a cloud model?") : t("Remember this?");
  return (
    <div role="group" aria-label={title} data-delegation-approval={delegation || connector ? a.message_id : undefined}
      tabIndex={delegation || connector ? -1 : undefined}
      className={cx("my-2 rounded-xl border", consent ? "arc-consent focus-ring border-line bg-raised p-4 shadow-raised" : "border-accent/40 bg-accent-soft/50 p-3")}>
      <div className={cx("flex items-center gap-2", consent ? "arc-consent-heading mb-2.5 text-title font-semibold" : "mb-2 text-[13px] font-medium")}>
        <Icon size={consent ? 18 : 15} className={cx("shrink-0", connector ? "text-warn" : "text-accent")} aria-hidden />
        <span>{title}</span>
        {a.kind !== "memory" && (
          <span className="ml-auto shrink-0 text-[11.5px] font-normal text-muted tabular-nums" aria-live="off">
            {left > 0 ? t("{time} left", { time: duration(left) }) : t("Expiring")}
          </span>
        )}
      </div>
      {a.kind === "command" && (
        <>
          <pre className="mb-2 max-h-48 overflow-auto rounded-md border border-line bg-raised px-3 py-2 font-mono text-[12.5px] whitespace-pre-wrap">{commandLine(a.command ?? "")}</pre>
          {a.reason && <p className="mb-2 text-[12.5px] text-muted">{a.reason}</p>}
          {a.outside_sandbox && <p className="mb-2 text-[12.5px] text-warn">{t("It reaches outside the project folder.")}</p>}
          <div className="flex flex-wrap gap-2">
            <Button variant="primary" disabled={busy} onClick={() => act({ allow: true })}>
              {t("Allow")}
            </Button>
            <Button disabled={busy} onClick={() => act({ allow: true, always: true })}>
              {t("Always allow")}
            </Button>
            <Button variant="quiet" disabled={busy} onClick={() => act({ allow: false })}>
              {t("Deny")}
            </Button>
          </div>
        </>
      )}
      {a.kind === "question" && (
        <>
          <p className="mb-2 whitespace-pre-wrap">{a.question}</p>
          <div className="mb-2 flex flex-wrap gap-2">
            {(signIn ? a.options?.slice(0, 2) : a.options)?.map((o, i) => (
              <Button key={i} disabled={busy} onClick={() => act({ choice: i })}>
                {o}
              </Button>
            ))}
            {!signIn && (
              <Button variant="quiet" disabled={busy} onClick={() => act({ choice: null })}>
                {t("You decide")}
              </Button>
            )}
          </div>
          {!signIn && (
            <form
              className="flex gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                if (text.trim()) void act({ text: text.trim() });
              }}
            >
              <input
                value={text}
                onChange={(e) => setText(e.target.value)}
                placeholder={t("Or write your answer")}
                autoComplete="off"
                autoCorrect="off"
                spellCheck={false}
                className="min-w-0 flex-1 rounded-md border border-edge bg-raised px-2 py-1.5 text-[13px] outline-none focus:border-accent"
              />
              <Button type="submit" disabled={busy || !text.trim()}>
                {t("Send")}
              </Button>
            </form>
          )}
        </>
      )}
      {a.kind === "memory" && <MemoryProposal a={a} busy={busy} act={act} />}
      {a.kind === "cloud_consent" && (
        <>
          {delegation ? <DelegationConsent text={a.text ?? ""} info={a.delegation} />
            : connector ? <ConnectorRequest text={a.text ?? ""} /> : <p className="mb-2 whitespace-pre-wrap wrap-anywhere">{a.text}</p>}
          <div data-delegation-actions className={cx("flex flex-wrap gap-2", consent && "mt-3")}>
            <Button variant="primary" disabled={busy} onClick={() => act({ allow: true })}>
              {connector ? t("Allow once") : delegation ? t("Confirm delegation") : t("Send to the cloud")}
            </Button>
            <Button variant="quiet" disabled={busy} onClick={() => act({ allow: false })}>
              {connector ? t("Deny") : delegation ? t("Do not delegate") : t("Keep it local")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

// Only localize the two known warnings from runner/delegation/access.rs.
// A changed warning or an unfamiliar payload must remain fully visible.
const scriptWarnings = new Set([
  "Allow this one operation? It may run code or change data immediately, even outside the copy. The result will be shared with the agent.",
  "Autorizzi questa singola operazione? Può eseguire codice o modificare dati subito, anche fuori dalla copia. Il risultato sarà condiviso con l’agente.",
]);
function blenderScript(text: string) {
  const [header, warning, separator, start] = text.split("\n", 4);
  if (!header || !/^Codex(?: \(GPT-6\.3 Astra\))? → Blender · execute_blender_code$/.test(header)
    || !warning || !scriptWarnings.has(warning) || separator !== ""
    || !start?.startsWith('{"code":"') || !text.endsWith("}")) return null;
  return { actor: header.split(" · ")[0] };
}

function ConnectorRequest({ text }: { text: string }) {
  const t = useT();
  const copy = consentCopy[useLang()];
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const script = blenderScript(text);
  const full = <pre id={id} role="region" aria-label={t("Requested action")} tabIndex={0}
    className="focus-ring mb-2 max-h-[34vh] overflow-auto overscroll-contain rounded-md border border-line bg-raised px-3 py-2 font-mono text-[12.5px] whitespace-pre-wrap wrap-anywhere select-text">
    {text}
  </pre>;
  if (!script) return full;
  return <div className="space-y-2 text-ui wrap-anywhere">
    <div className="flex items-center gap-2 font-medium"><Plug size={15} className="shrink-0 text-muted" aria-hidden />{script.actor}</div>
    <div className="space-y-1">
      <p className="font-medium text-warn">{copy.risk}</p>
      <p className="text-small">{copy.result}</p>
    </div>
    <button type="button" className="focus-ring inline-flex min-h-6 items-center gap-1 rounded text-small font-medium text-accent hover:underline"
      aria-expanded={expanded} aria-controls={expanded ? id : undefined} onClick={() => setExpanded(!expanded)}>
      {expanded ? t("Hide code") : t("Inspect code")}<ChevronDown size={14} className={expanded ? "rotate-180" : ""} aria-hidden />
    </button>
    {expanded && full}
  </div>;
}

function TaskSummary({ heading, task, info, terms }: {
  heading: string; task: string; info: NonNullable<Approval["delegation"]>; terms: string;
}) {
  const t = useT();
  const copy = consentCopy[useLang()];
  const [expanded, setExpanded] = useState(false);
  const [more, setMore] = useState(false);
  const taskId = useId();
  const termsId = useId();
  const review = info.reviewer === "claude" ? "Claude Code" : info.reviewer === "grok" ? "Grok" : null;
  const long = task.length > 138 || task.includes("\n");
  const short = (task.trimStart().split("\n", 1)[0] ?? "").trim();
  const first = short.match(/^.{28,135}?[.!?](?=\s|$)/u)?.[0];
  const preview = first ?? (short.length > 138 ? Array.from(short).slice(0, 136).join("").replace(/\s+\S*$/, "") : short);
  return (
    <div className="arc-consent-summary space-y-2.5 text-small text-ink">
      <div>
        <div className="mb-1 flex flex-wrap items-center justify-between gap-x-2 gap-y-1">
          <div className="flex min-w-0 items-center gap-1.5 text-muted">
            <Folder size={14} className="shrink-0" aria-hidden /><bdi className="select-text">{info.project}</bdi>
          </div>
          {long && <button type="button" className="focus-ring inline-flex min-h-6 items-center gap-1 rounded font-medium text-accent hover:underline"
            aria-expanded={expanded} aria-controls={taskId} onClick={() => setExpanded(!expanded)}>
            {expanded ? t("Hide full task") : t("Full task")}<ChevronDown size={14} aria-hidden className={expanded ? "rotate-180" : ""} />
          </button>}
        </div>
        <div id={taskId} className="text-ui">
          {expanded || !long ? <div role="region" aria-label={heading} tabIndex={0}
            className="focus-ring max-h-[28vh] overflow-y-auto overscroll-contain rounded-sm whitespace-pre-wrap select-text">{task}</div>
            : <p className="select-text">{preview}{!first && "…"}</p>}
        </div>
      </div>
      <div className="rounded-lg bg-accent-soft/50 px-3 py-2">
        <div className="arc-consent-team">
          <div>
            <div className="text-ui font-semibold">{info.astra ? "Codex · GPT-6.3 Astra" : "Codex"}</div>
            <div className="text-muted">{t("Edits a copy")}</div>
          </div>
          {review && <>
            <ArrowRight size={16} className="text-muted" aria-hidden />
            <div><div className="text-ui font-semibold">{review}</div>
              <div className="text-muted">{info.reviewer === "claude" ? copy.review : copy.opinion}</div>
            </div>
          </>}
        </div>
        <p className="mt-1.5 font-medium">{copy.files}</p>
      </div>
      {info.connectors.length > 0 && <div className="space-y-1">
        <div className="flex items-center gap-1.5 text-ui font-semibold"><Plug size={14} className="shrink-0 text-muted" aria-hidden />
          <bdi>{info.connectors.join(", ")}</bdi></div>
        <p>{info.can_write ? (info.review_reads ? copy.team : copy.editor) : (info.review_reads ? copy.readers : copy.reader)}</p>
        {info.can_write && <p className="font-medium">{copy.changes}</p>}
        {info.temporary_blender && <p className="text-muted">{copy.scene}</p>}
      </div>}
      {info.unavailable.length > 0 && <p className="flex items-center gap-1.5 text-[12.5px] font-medium text-warn">
        <TriangleAlert size={14} className="shrink-0" aria-hidden />{t("{names} not included in this task", { names: info.unavailable.join(", ") })}</p>}
      <div className="flex items-start gap-1.5 border-t border-line pt-2.5">
        <CloudUpload size={15} className="mt-0.5 shrink-0 text-muted" aria-hidden />
        <div className="min-w-0">
          <span>{info.connectors.length ? copy.cloudWithResults : copy.cloud}</span>{" "}
          <button type="button" className="focus-ring rounded font-medium whitespace-nowrap text-accent underline underline-offset-2" aria-expanded={more} aria-controls={termsId}
            onClick={() => setMore(!more)}>{more ? t("Hide details") : t("How it works")}</button>
          <div id={termsId} hidden={!more} className="mt-2 whitespace-pre-wrap select-text">{terms}</div>
        </div>
      </div>
    </div>
  );
}

// The host supplies the destination, disclosure with optional steps, task title
// and the whole brief. Use only its separators, regardless of UI language.
function DelegationConsent({ text, info }: { text: string; info?: Approval["delegation"] }) {
  const t = useT();
  const sections = /^([^\n]+)\n\n([^\n]+(?:\n[^\n]+)*)\n\n([^\n]+)\n([\s\S]+)$/.exec(text.replaceAll("\r\n", "\n"));
  if (info && sections?.[2] && sections[3] && sections[4] && (!info.reviewer || ["claude", "grok"].includes(info.reviewer))) {
    return <TaskSummary heading={sections[3]} task={sections[4]} info={info} terms={sections[2]} />;
  }
  const [disclosure, ...steps] = sections?.[2]?.split("\n") ?? [text];
  return (
    <div className="mb-2 space-y-2 text-[13px] wrap-anywhere">
      {sections && (
        <>
          <div className="font-medium">{sections[3]}</div>
          <div
            role="region"
            aria-label={sections[3]}
            tabIndex={0}
            className="focus-ring max-h-[clamp(4.5rem,16vh,9rem)] overflow-y-auto overscroll-contain rounded-md border border-line bg-raised px-3 py-2 whitespace-pre-wrap select-text"
          >
            {sections[4]}
          </div>
        </>
      )}
      {steps.length > 0 && (
        <ol className="list-decimal space-y-1 pl-5 marker:font-medium marker:text-accent">
          {steps.map((step, index) => <li key={index} className="pl-1">{step}</li>)}
        </ol>
      )}
      <p className="text-[12.5px] whitespace-pre-wrap text-muted">{disclosure}</p>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 font-medium">
        {sections && <bdi>{sections[1]}</bdi>}
        <span>{t("Uses your account quota")}</span>
      </div>
    </div>
  );
}

/**
 * Something Arc proposes to remember (protocol 1.30.0): the person may reword it before confirming, as today.
 * No answer is not a no: it stays pending after the answer, and waits on the Memory page.
 */
function MemoryProposal({ a, busy, act }: { a: Approval; busy: boolean; act: (answer: Omit<ApprovalAnswer, "answered_at">) => Promise<void> }) {
  const t = useT();
  const [text, setText] = useState(a.text ?? "");
  const rewritten = text.trim() !== (a.text ?? "").trim();
  return (
    <>
      <textarea
        value={text}
        onChange={(e) => setText(e.target.value)}
        aria-label={t("What Arc will remember")}
        rows={Math.min(6, Math.max(2, Math.ceil(text.length / 80)))}
        autoComplete="off"
        autoCorrect="off"
        spellCheck={false}
        className="mb-2 block w-full resize-y rounded-md border border-edge bg-raised px-2.5 py-1.5 text-[13.5px] leading-relaxed outline-none focus:border-accent"
      />
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" disabled={busy || !text.trim()} onClick={() => act(rewritten ? { allow: true, text: text.trim() } : { allow: true })}>
          {t("Remember")}
        </Button>
        <Button variant="quiet" disabled={busy} onClick={() => act({ allow: false })}>
          {t("Do not remember")}
        </Button>
        <span className="text-[12px] text-faint">{t("Unanswered, it waits for you on the Memory page.")}</span>
      </div>
    </>
  );
}

function answerText(a: Approval, t: ReturnType<typeof useT>): string {
  if (a.kind === "memory" && (a.status === "expired" || a.status === "withdrawn")) return t("Waiting on the Memory page");
  if (a.status === "expired") return t("No answer in time");
  if (a.status === "withdrawn") return t("No longer needed");
  const x = a.answer;
  if (!x) return t("Answered");
  if (a.kind === "question") {
    if (a.reason === "browser_sign_in") {
      return (x.choice === 0 || x.choice === 1) ? a.options?.[x.choice] ?? t("Answered") : t("Answered");
    }
    if (x.text) return x.text;
    if (x.choice == null) return t("You decide");
    return a.options?.[x.choice] ?? t("Answered");
  }
  if (a.kind === "memory") return x.allow ? t("Remembered") : t("Not remembered");
  if (a.kind === "cloud_consent" && a.reason === "delegate_edit") return x.allow ? t("Delegation approved") : t("Delegation declined");
  if (a.kind === "cloud_consent" && a.reason === "delegate_connector") return x.allow ? t("Allowed once") : t("Denied");
  if (x.allow) return x.always ? t("Always allowed") : t("Allowed");
  return t("Denied");
}

function ResolvedLine({ a }: { a: Approval }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const ok = a.status === "answered" && (a.answer?.allow || a.kind === "question");
  const subject = a.kind === "command" ? commandLine(a.command ?? "") : a.kind === "question" ? a.question : (a.answer?.text ?? a.text);
  const delegation = a.kind === "cloud_consent" && a.reason === "delegate_edit";
  const connector = a.kind === "cloud_consent" && a.reason === "delegate_connector";
  const firstLine = subject?.split("\n", 1)[0];
  const label = connector ? firstLine : delegation ? firstLine?.replace(/ · [^·]*$/, "") : subject;
  const waiting = a.kind === "memory" && (a.status === "expired" || a.status === "withdrawn");
  return (
    <div className="my-0.5 text-[12.5px] text-muted">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left hover:bg-panel">
        {ok ? <Check size={13} className="shrink-0 text-ok" /> : <X size={13} className="shrink-0 text-faint" />}
        <span className="shrink-0">{answerText(a, t)}</span>
        <span className={cx("min-w-0 truncate text-[12px] text-muted", !delegation && "font-mono")}>{label}</span>
        <ChevronRight size={13} className={cx("ml-auto shrink-0 transition-transform", open && "rotate-90")} />
      </button>
      {open && (connector ? <ConnectorRequest text={a.text ?? ""} /> : delegation
        ? <div className="mt-2 ml-5"><DelegationConsent text={a.text ?? ""} info={a.delegation} /></div>
        : <pre className="mt-1 ml-5 rounded-md border border-line bg-raised px-3 py-2 font-mono text-[12px] whitespace-pre-wrap">{subject}</pre>)}
      {open && waiting && (
        <button type="button" onClick={() => openPage("memory")} className="mt-1 ml-5 text-[12.5px] text-accent hover:underline">
          {t("Open Memory")}
        </button>
      )}
    </div>
  );
}

/** A job's cards: pending ones in full, the answered ones folded into one line. */
export function ApprovalList({ ids }: { ids: string[] }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const all = useStore(useShallow((s) => ids.map((id) => s.conv?.approvals[id] ?? s.answered[id] ?? s.app.approvals[id])));
  const pending = ids.filter((_, i) => all[i]?.status === "pending" || !all[i]);
  const done = ids.filter((_, i) => all[i] && all[i]!.status !== "pending");
  return (
    <div>
      {done.length > 0 && (
        <div className="my-1">
          <button type="button" onClick={() => setOpen(!open)} className="flex items-center gap-1.5 rounded px-1 py-0.5 text-[12.5px] text-muted hover:bg-panel">
            <ChevronRight size={13} className={cx("transition-transform", open && "rotate-90")} />
            {done.length === 1 ? t("1 earlier request") : t("{n} earlier requests", { n: done.length })}
          </button>
          {open && (
            <div className="ml-3">
              {done.map((id) => (
                <ApprovalCard key={id} id={id} />
              ))}
            </div>
          )}
        </div>
      )}
      {pending.map((id) => (
        <ApprovalCard key={id} id={id} />
      ))}
    </div>
  );
}

import { useState } from "react";
import { commandLine } from "@/state/command";
import { Check, ChevronRight, CircleHelp, ShieldAlert, TerminalSquare, X } from "lucide-react";
import type { Approval, ApprovalAnswer } from "@/contract";
import { newId } from "@/api/client";
import { useShallow } from "zustand/react/shallow";
import { useT } from "@/i18n/i18n";
import { memoryError } from "@/pages/memory/texts";
import { openPage } from "@/pages/route";
import { api, errorText, toast, useStore } from "@/state/store";
import { Button, cx, duration, useNow } from "./common";

export function useApproval(id: string): Approval | undefined {
  return useStore((s) => s.conv?.approvals[id] ?? s.answered[id] ?? s.app.approvals[id]);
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
  const left = a.expires_at - now;
  const act = async (answer: Omit<ApprovalAnswer, "answered_at">) => {
    setBusy(true);
    await send(a, answer);
    setBusy(false);
  };
  const Icon = a.kind === "command" ? TerminalSquare : a.kind === "question" ? CircleHelp : ShieldAlert;
  const title =
    a.kind === "command" ? t("Arc asks to run a command") : a.kind === "question" ? t("Arc asks you") : a.kind === "cloud_consent" ? t("Send this to a cloud model?") : t("Remember this?");
  return (
    <div role="group" aria-label={title} className="my-2 rounded-xl border border-accent/40 bg-accent-soft/50 p-3">
      <div className="mb-2 flex items-center gap-2 text-[13px] font-medium">
        <Icon size={15} className="text-accent" />
        <span>{title}</span>
        {a.kind !== "memory" && (
          <span className="ml-auto text-[11.5px] font-normal text-faint">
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
          <p className="mb-2 whitespace-pre-wrap">{a.text}</p>
          <div className="flex gap-2">
            <Button variant="primary" disabled={busy} onClick={() => act({ allow: true })}>
              {t("Send to the cloud")}
            </Button>
            <Button variant="quiet" disabled={busy} onClick={() => act({ allow: false })}>
              {t("Keep it local")}
            </Button>
          </div>
        </>
      )}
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
  if (x.allow) return x.always ? t("Always allowed") : t("Allowed");
  return t("Denied");
}

function ResolvedLine({ a }: { a: Approval }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const ok = a.status === "answered" && (a.answer?.allow || a.kind === "question");
  const subject = a.kind === "command" ? commandLine(a.command ?? "") : a.kind === "question" ? a.question : (a.answer?.text ?? a.text);
  const waiting = a.kind === "memory" && (a.status === "expired" || a.status === "withdrawn");
  return (
    <div className="my-0.5 text-[12.5px] text-muted">
      <button type="button" onClick={() => setOpen(!open)} className="flex w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left hover:bg-panel">
        {ok ? <Check size={13} className="shrink-0 text-ok" /> : <X size={13} className="shrink-0 text-faint" />}
        <span className="shrink-0">{answerText(a, t)}</span>
        <span className="min-w-0 truncate font-mono text-[12px] text-faint">{subject}</span>
        <ChevronRight size={13} className={cx("ml-auto shrink-0 transition-transform", open && "rotate-90")} />
      </button>
      {open && <pre className="mt-1 ml-5 rounded-md border border-line bg-raised px-3 py-2 font-mono text-[12px] whitespace-pre-wrap">{subject}</pre>}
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

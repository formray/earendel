import { msg, useLang, useT } from "@/i18n/i18n";
import { List } from "@/kit";
import { navigate } from "@/state/route";
import { useStore } from "@/state/store";
import type { ProjectDecision, Verification } from "@/workspace/api";
import { when } from "./common";
import { VerificationReceipt } from "./VerificationReceipt";

const status = {
  delivered: msg("Project delivered"),
  partial: msg("Partial delivery"),
  stopped: msg("Stopped before finishing"),
  failed: msg("Job not completed"),
  applied: msg("Changes applied"),
  undone: msg("Undone"),
};

const reviewStatus = {
  running: msg("Review by {agent} in progress"),
  completed: msg("Review by {agent} completed"),
  failed: msg("Review by {agent} failed"),
  cancelled: msg("Review by {agent} cancelled"),
  interrupted: msg("Review by {agent} interrupted"),
};

const nextStep = {
  review_failures: msg("Check the failed runs or checks before continuing."),
  inspect_interruption: msg("Open the original chat to see where work stopped."),
  test_modified_files: msg("No run recorded for this change. Test the modified files."),
};

/** Projected by the host from the original job or an approved edit. No
 * command text, chat content, diffs or raw terminal output. */
export type ProjectHistoryEntry = {
  conversation_id: string;
  at: number;
  source: "arc" | "codex";
  status: keyof typeof status;
  files: string[];
  reviews?: { agent: "claude" | "grok"; status: keyof typeof reviewStatus }[];
  runs: { script?: string; exit_code: number | null; number?: string }[];
  checks_passed: number;
  checks_failed: number;
  verification?: Verification | null;
  next?: keyof typeof nextStep;
};

type Props = {
  history: ProjectHistoryEntry[];
  conversation: string;
  project: string;
  close: () => void;
  busy: boolean;
};

const categories = {
  database: msg("Database|project"),
  language: msg("Programming language|project"),
  format: msg("File format|project"),
  currency: msg("Currency|project"),
  time_unit: msg("Time unit|project"),
  operation: msg("Operation|project"),
  rule: msg("Project rule"),
};
const choiceNames = {
  seconds: msg("seconds|project"), milliseconds: msg("milliseconds|project"), "offline only": msg("offline only|project"),
};

export function ProjectDecisions({ decisions, project, conversation, close, busy }: Omit<Props, "history"> & { decisions: ProjectDecision[] }) {
  const t = useT();
  const lang = useLang();
  const chats = useStore(s => s.app.conversations);
  if (!decisions.length) return null;
  return <section className="mt-3 mb-4">
    <h3 className="text-[13px] font-medium">{t("Choices found in your messages")}</h3>
    <p className="mt-1 mb-2 text-[12px] text-muted">
      {t("Arc shows project rules and the latest choice in each category. Turn off memory in the original chat to exclude its choices.")}
    </p>
    <List label={t("Project choices")}>
      {decisions.map(({ category, choice, at, conversation_id }, index) => {
        const origin = chats[conversation_id];
        const linked = origin && !origin.archived && origin.project === project && origin.id !== conversation;
        const value = category !== "rule" && Object.hasOwn(choiceNames, choice) ? t(choiceNames[choice as keyof typeof choiceNames]) : choice;
        return <li key={category + ":" + conversation_id + ":" + at + ":" + index} className="px-3 py-2 text-[13px]">
          <div className="flex flex-wrap items-baseline gap-2">
            <span className="text-muted">{t(categories[category])}</span>
            <strong className="font-medium whitespace-normal wrap-anywhere">{value}</strong>
            <span className="ml-auto text-[12px] text-muted">{when(at, lang)}</span>
          </div>
          {linked ? <button className="focus-ring max-w-full truncate text-[12px] text-accent hover:underline" type="button" disabled={busy}
            onClick={() => { close(); navigate(origin.id); }}>{origin.title || t("Original chat")}</button>
            : <span className="text-[12px] text-muted">{conversation_id === conversation ? t("This chat") : t("Original chat")}</span>}
        </li>;
      })}
    </List>
  </section>;
}

export function ProjectHistory({ history, conversation, project, close, busy }: Props) {
  const t = useT();
  const lang = useLang();
  const chats = useStore(s => s.app.conversations);
  if (!history.length) return null;
  return <section className="mt-3">
    <h3 className="text-[13px] font-medium">{t("Recent work")}</h3>
    <p className="mb-2 mt-1 text-[12px] text-muted">
      {t("Arc reads the latest project activity on this Mac. Turn off personal memory in the original chat to hide its work.")}
    </p>
    <List label={t("Recent work")}>
      {history.map((row, i) => {
        const origin = chats[row.conversation_id];
        const linked = origin && !origin.archived && origin.project === project && origin.id !== conversation;
        return <li key={i} className="px-3 py-2.5 text-[13px] [overflow-wrap:anywhere]">
          <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
            <span className="font-medium">{row.source === "codex" ? "Codex" : "Arc"} · {t(status[row.status])}</span>
            <span className="ml-auto text-[12px] text-muted">{when(row.at, lang)}</span>
          </div>
          {!!row.files.length && <p className="mt-1 select-text font-mono text-[12px]">{row.files.join(" · ")}</p>}
          {row.source === "codex" && row.reviews && <div className="mt-1 text-[12px] text-muted">
            {row.reviews.length ? row.reviews.map(review => <p key={review.agent}>
              {t(reviewStatus[review.status], { agent: review.agent === "claude" ? "Claude" : "Grok" })}
            </p>) : t("No linked review")}
          </div>}
          {row.runs.map((run, j) => <p key={j} className="mt-1 flex flex-wrap gap-x-2 text-[12px] text-muted">
            <span>{run.script ?? t("Command ran")}</span>
            {run.exit_code != null && <span className={run.exit_code ? "text-bad" : undefined}>{t("Exit code {code}", { code: run.exit_code })}</span>}
            {run.number !== undefined && <span className="select-text">{t("Printed {number}", { number: run.number })}</span>}
          </p>)}
          {!!(row.checks_passed + row.checks_failed) && <p className="mt-1 text-[12px] text-muted">
            {t("Checks: {passed} passed, {failed} failed", { passed: row.checks_passed, failed: row.checks_failed })}
          </p>}
          {row.verification && <VerificationReceipt check={row.verification} />}
          {row.next && row.verification?.status !== "stale" && <p className="mt-1 text-[12px]">{t(nextStep[row.next])}</p>}
          {linked
            ? <button className="focus-ring mt-1 max-w-full truncate text-[12px] text-accent hover:underline" type="button" disabled={busy}
                onClick={() => { close(); navigate(origin.id); }}>{origin.title || t("Original chat")}</button>
            : <span className="mt-1 block text-[12px] text-muted">{row.conversation_id === conversation ? t("This chat") : t("Original chat")}</span>}
        </li>;
      })}
    </List>
  </section>;
}

import { useEffect, useState } from "react";
import { Network } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { api } from "@/state/store";
import { ConfirmDialog, cx, EmptyState, Notice, Spinner } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { agentsApi, type AgentRow, type AgentsState } from "./api";
import { AgentRowView } from "./AgentRowView";
import { CommandOutput } from "./CommandOutput";
import { currentCommand, stopTarget } from "./model";
import { backToChat } from "../route";

/** How often the page asks the host while it is shown (AgentsPanel.swift polls once a second). */
export const POLL_MS = 1000;

type StopRequest = { row: AgentRow; commandJob?: string };

/**
 * Arc's jobs and their helpers as trees that follow the host (AgentsPanel.swift): newest first, a Stop per
 * row while it can stop, asked first. The host words every state; this page only draws.
 */
export function AgentsPage() {
  const t = useT();
  const [host] = useState(() => agentsApi(api()));
  /** `undefined` until the first answer; `null` when the host has no agent state. */
  const [state, setState] = useState<AgentsState | null | undefined>(undefined);
  const [asking, setAsking] = useState<StopRequest | null>(null);
  const [stopping, setStopping] = useState<Set<string>>(() => new Set());
  const [refused, setRefused] = useState<"failed" | "stale" | null>(null);

  useEffect(() => {
    let live = true;
    let busy = false;
    const poll = () => {
      if (busy) return;
      busy = true;
      host.state().then(
        (s) => live && setState(s),
        () => live && setState(null),
      ).finally(() => (busy = false));
    };
    poll();
    const id = setInterval(poll, POLL_MS);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [host]);

  const stop = async ({ row, commandJob }: StopRequest) => {
    if (!state || stopping.has(row.id)) return;
    try {
      if (commandJob !== undefined) {
        // A process can end between opening the dialog and clicking Stop, even before the next poll.
        if (!currentCommand(state, commandJob, row) || !currentCommand(await host.state(), commandJob, row)) {
          setRefused("stale");
          return;
        }
        await host.stopHelper(row.id);
      } else {
        const target = stopTarget(row.id, state);
        await ("chat" in target ? host.stopChat(target.chat) : host.stopHelper(target.helper));
      }
      setStopping((s) => new Set(s).add(row.id));
      setRefused(null);
    } catch {
      setRefused("failed");
    }
  };

  const jobs = state?.jobs ?? [];
  const subtitle = !state ? "" : state.active ? t("Arc and its helpers, live.") : t("{status}. Below: Arc’s recent agents and how they went.", { status: state.empty_text || t("No agent at work") });

  return (
    <PageFrame onBack={backToChat} title={t("Agents")}>
      {subtitle && jobs.length > 0 && <p className="mb-5 text-[13.5px] text-muted">{subtitle}</p>}
      {refused && <Notice>{refused === "stale" ? t("This process is no longer available. Nothing was stopped.") : t("Earendel did not stop it. Try again.")}</Notice>}
      {state === undefined ? (
        <p className="appear-late flex items-center gap-2 py-6 text-[13px] text-muted">
          <Spinner />
          {t("Loading…")}
        </p>
      ) : state === null ? (
        <EmptyState icon={<Network size={22} />} title={t("Agent state not available")} />
      ) : !jobs.length ? (
        <EmptyState icon={<Network size={22} />} title={state.empty_text || t("No agent at work")}>
          {t("When Arc hands part of the work to a helper, you see it here and can stop it.")}
        </EmptyState>
      ) : (
        <ul aria-label={t("Agents")} className="space-y-3">
          {jobs.map((job) => (
            <li key={job.id} className="rounded-xl border border-line bg-raised">
              <AgentRowView row={job} child={false} stopping={stopping.has(job.id)} onStop={() => setAsking({ row: job })} />
              {!!job.agents?.length && (
                <ul aria-label={t("Helpers of {role}", { role: job.role_text || "Arc" })} className="pb-2">
                  {job.agents.map((a, i) => (
                    <li key={a.id} className="relative pl-9">
                      {/* The branch: down from the job, across to this row's mark; the last one ends it. */}
                      <span aria-hidden className={cx("absolute left-[22px] w-px bg-accent/35", i === job.agents!.length - 1 ? "top-0 h-[22px]" : "inset-y-0")} />
                      <span aria-hidden className="absolute top-[22px] left-[22px] h-px w-3 bg-accent/35" />
                      <AgentRowView row={a} child stopping={stopping.has(a.id)} onStop={() => setAsking({ row: a })} />
                    </li>
                  ))}
                </ul>
              )}
              {!!job.commands?.length && (
                <div className="mx-4 border-t border-line pt-3 pb-1">
                  <h3 className="text-[12px] font-medium text-muted">{t("Background processes")}</h3>
                  <ul aria-label={t("Background processes")}>
                    {job.commands.map((command) => (
                      <li key={command.id}>
                        <AgentRowView row={command} child command stopping={stopping.has(command.id)} onStop={() => setAsking({ row: command, commandJob: job.id })} />
                        <CommandOutput host={host} id={command.id} role={command.role_text || t("Background process")} interval={POLL_MS} />
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {asking && (
        <ConfirmDialog
          title={asking.commandJob !== undefined ? t("Stop {process}?", { process: asking.row.role_text || t("Background process") }) : t("Stop this work of Arc?")}
          text={asking.commandJob !== undefined
            ? t("Only this background process will stop. Arc will continue working on the job.")
            : t("Arc stops here: what it already wrote stays, and you can pick up with a new message. Stopping a helper does not stop the rest.")}
          action={t("Stop")}
          danger
          onConfirm={() => stop(asking)}
          onClose={() => setAsking(null)}
        />
      )}
    </PageFrame>
  );
}

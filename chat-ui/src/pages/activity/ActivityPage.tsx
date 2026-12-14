import { useEffect, useState } from "react";
import { MessageSquare, Terminal } from "lucide-react";
import type { Job } from "@/contract";
import { useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { api, useStore } from "@/state/store";
import { ConfirmDialog, EmptyState, Notice, Section, Select, Spinner } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { agentsApi, type AgentsState } from "../agents/api";
import { activityApi } from "./api";
import { JobCard, StopButton } from "./JobList";
import { byProject, filterJobs, helpersOf, projectsOf, stateOf, STATES, type ActivityState } from "./model";
import { backToChat } from "../route";

/** How often the page asks the host for the journals while it is shown. */
export const POLL_MS = 2000;


/** The state filter's «All states»: the kit's Select takes no empty value. */
const ALL = "all";

/** What Stop stops: a job or a chat answer through its chat (AgentsPanel.swift `agentStopChat`), or one helper alone. */
type Stoppable = { conversation: string } | { helper: string };

/**
 * Arc's activity (TerminalPage.swift): what Arc did in every chat, by project, with the work in progress on
 * top and its Stop. The host keeps the journals and words the steps; this page only draws and filters.
 */
export function ActivityPage() {
  const t = useT();
  const [host] = useState(() => activityApi(api()));
  const [agentsHost] = useState(() => agentsApi(api()));
  /** The agent trees, for the helpers under each job; `null` while the host does not give them. */
  const [agents, setAgents] = useState<AgentsState | null>(null);
  /** `undefined` until the first answer; `null` when the host does not answer. */
  const [jobs, setJobs] = useState<Job[] | null | undefined>(undefined);
  /** When the host last answered: running jobs count their time up to it. */
  const [now, setNow] = useState(0);
  const [project, setProject] = useState("");
  const [state, setState] = useState<ActivityState | "">("");
  const [asking, setAsking] = useState<Stoppable | null>(null);
  const [halting, setHalting] = useState<Set<string>>(() => new Set());
  const [refused, setRefused] = useState(false);
  const app = useStore((s) => s.app);

  useEffect(() => {
    let live = true;
    let busy = false;
    const poll = () => {
      if (busy) return;
      busy = true;
      const work = host.jobs().then(
        (j) => {
          if (!live) return;
          setJobs(j);
          setNow(Date.now());
        },
        () => live && setJobs(null),
      );
      Promise.allSettled([work, agentsHost.state().then((a) => live && setAgents(a), () => live && setAgents(null))]).finally(() => (busy = false));
    };
    poll();
    const id = setInterval(poll, POLL_MS);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [host, agentsHost]);

  const stop = async (target: Stoppable) => {
    const key = "helper" in target ? target.helper : target.conversation;
    setHalting((s) => new Set(s).add(key));
    try {
      await ("helper" in target ? agentsHost.stopHelper(target.helper) : host.stop(target.conversation));
      setRefused(false);
    } catch {
      setRefused(true);
      setHalting((s) => {
        const next = new Set(s);
        next.delete(key);
        return next;
      });
    }
  };

  const all = jobs ?? [];
  const projects = projectsOf(all);
  const shown = filterJobs(all, { project: project || undefined, state: state || undefined });
  const working = shown.filter((j) => stateOf(j) === "running");
  const history = byProject(shown.filter((j) => stateOf(j) !== "running"));
  const titleOf = (id: string) => app.conversations[id]?.title ?? "";
  // Chat answers under way that are not a job's: the stream knows them, the journals do not.
  const answers = Object.entries(app.running)
    .filter(([id, turns]) => turns.length > 0 && !all.some((j) => j.conversation_id === id && stateOf(j) === "running"))
    .map(([id]) => id);
  const showNow = !state || state === "running";
  const card = (job: Job) => (
    <JobCard
      key={job.id}
      job={job}
      heading={job.request || titleOf(job.conversation_id)}
      now={now}
      helpers={helpersOf(job, all, agents)}
      halting={halting}
      onOpen={() => navigate(job.conversation_id)}
      onStop={() => setAsking({ conversation: job.conversation_id })}
      onStopHelper={(helper) => setAsking({ helper })}
    />
  );

  return (
    <PageFrame onBack={backToChat} title={t("Arc’s activity")}>
      <p className="mb-4 text-[13.5px] text-muted">{t("What Arc did across all chats, by project, with the work in progress on top.")}</p>
      <div className="mb-6 flex flex-wrap gap-2">
        <Select label={t("Filter by state")} value={state || ALL} options={[{ id: ALL, label: t("All states") }, ...STATES.map((s) => ({ id: s.id, label: t(s.label) }))]} onChange={(v) => setState(v === ALL ? "" : (v as ActivityState))} />
        <Select label={t("Filter by project")} value={projects.indexOf(project) + 1} options={[{ id: 0, label: t("All projects") }, ...projects.map((p, i) => ({ id: i + 1, label: p }))]} onChange={(i) => setProject(projects[i - 1] ?? "")} />
      </div>
      {refused && <Notice>{t("Earendel did not stop it. Try again.")}</Notice>}
      {jobs === undefined ? (
        <p className="appear-late flex items-center gap-2 py-6 text-[13px] text-muted">
          <Spinner />
          {t("Loading…")}
        </p>
      ) : (
        <>
          {showNow && (
            <Region title={t("In progress")}>
              {jobs === null ? (
                <p className="text-[13px] text-muted">{t("Earendel’s module is not answering: work in progress is not available.")}</p>
              ) : !working.length && !answers.length ? (
                <p className="text-[13px] text-muted">{t("Arc is not working.")}</p>
              ) : (
                <div className="space-y-3">
                  {answers.map((id) => (
                    <AnswerRow key={id} title={titleOf(id)} halting={halting.has(id)} onOpen={() => navigate(id)} onStop={() => setAsking({ conversation: id })} />
                  ))}
                  {working.map(card)}
                </div>
              )}
            </Region>
          )}
          {jobs !== null &&
            (!shown.length ? (
              <Region title={t("History")}>
                {project || state ? (
                  <p className="text-[13px] text-muted">{t("No work with these filters.")}</p>
                ) : (
                  <EmptyState icon={<Terminal size={22} />} title={t("Arc has not worked on a project yet.")}>
                    {t("When Arc works on a project, its steps, commands and files appear here.")}
                  </EmptyState>
                )}
              </Region>
            ) : (
              history.map((g) => (
                <Region key={g.project} title={g.project}>
                  <div className="space-y-3">{g.jobs.map(card)}</div>
                </Region>
              ))
            ))}
        </>
      )}
      {asking && (
        <ConfirmDialog
          title={t("Stop this work of Arc?")}
          text={t("Arc stops here: what it already wrote stays, and you can pick up with a new message. Stopping a helper does not stop the rest.")}
          action={t("Stop")}
          danger
          onConfirm={() => stop(asking)}
          onClose={() => setAsking(null)}
        />
      )}
    </PageFrame>
  );
}

/** A titled section that assistive technology lists as a region. */
function Region({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section aria-label={title}>
      <Section title={title}>{children}</Section>
    </section>
  );
}

function AnswerRow({ title, halting, onOpen, onStop }: { title: string; halting: boolean; onOpen: () => void; onStop: () => void }) {
  const t = useT();
  const label = title || t("Chat without a title");
  return (
    <div role="group" aria-label={`${label}, ${t("Answering in the chat")}`} className="flex items-start gap-3 rounded-xl border border-line bg-raised px-4 py-3">
      <MessageSquare size={16} aria-hidden className="mt-0.5 shrink-0 text-accent" />
      <div className="min-w-0 flex-1">
        <button type="button" onClick={onOpen} className="block max-w-full truncate text-left text-[13px] font-semibold hover:text-accent hover:underline">
          {label}
        </button>
        <p className="mt-0.5 text-[12px] text-muted">{t("Answering in the chat")}</p>
      </div>
      <StopButton label={label} halting={halting} onStop={onStop} />
    </div>
  );
}

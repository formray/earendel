import { useEffect, useRef, useState } from "react";
import { BadgeCheck, CalendarClock, ChevronDown, CircleCheck, CircleStop, Clock, Equal, History, Pause, Pencil, Play, Plus, Trash2, TriangleAlert } from "lucide-react";
import { ApiError } from "@/api/client";
import { useLang, useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { api } from "@/state/store";
import { Badge, Button, ConfirmDialog, cx, EmptyState, Notice, Spinner } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { routinesApi, type Routine, type RoutineList } from "./api";
import { afterSave, failure, needsWatch, outcomeName, runLine, when } from "./model";
import { RoutineEditor } from "./RoutineEditor";
import { backToChat } from "../route";

/** Seconds between two looks while a run is under way, and the first list's tries (RoutinesController). */
export const WATCH_MS = 5000;
export const FIRST_TRIES = 5;
export const RETRY_MS = 2000;

/**
 * Saved requests Arc repeats on a project (RoutinesView.swift): the host owns them and runs them; this page
 * lists them, follows a run while it is under way, and sends the person's changes.
 */
export function RoutinesPage() {
  const t = useT();
  const lang = useLang();
  const [host] = useState(() => routinesApi(api()));
  const [list, setList] = useState<RoutineList | null>(null);
  const [projects, setProjects] = useState<{ id: string; name: string }[]>([]);
  /** The last refusal: `load` for the list, else an action's reason. */
  const [problem, setProblem] = useState<{ kind: "load"; status: number } | { kind: "action"; reason?: string } | null>(null);
  const [editing, setEditing] = useState<Routine | "new" | null>(null);
  const [deleting, setDeleting] = useState<Routine | null>(null);
  /** Each change of `round` asks the host for the list; a timer may bump it while a run is under way. */
  const [round, setRound] = useState(0);
  const reload = () => setRound((n) => n + 1);
  const tries = useRef(0);
  const loaded = useRef(false);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let live = true;
    const again = (ms: number) => (timer = setTimeout(() => setRound((n) => n + 1), ms));
    host.list().then(
      (l) => {
        if (!live) return;
        tries.current = 0;
        loaded.current = true;
        setList(l);
        setProblem((p) => (p?.kind === "load" ? null : p));
        if (needsWatch(l)) again(WATCH_MS);
      },
      (e) => {
        if (!live) return;
        setProblem({ kind: "load", status: e instanceof ApiError ? e.status : 0 });
        // Before the first list the page asks again by itself.
        if (!loaded.current && tries.current < FIRST_TRIES) {
          tries.current += 1;
          again(RETRY_MS);
        }
      },
    );
    host.projects().then((p) => live && setProjects(p), () => {});
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [host, round]);

  const act = async (send: () => Promise<unknown>) => {
    try {
      await send();
      setProblem(null);
    } catch (e) {
      setProblem({ kind: "action", reason: e instanceof ApiError ? e.code : undefined });
    }
    reload();
  };

  const routines = list?.routines ?? [];
  const projectName = (id: string) => projects.find((p) => p.id === id)?.name ?? id;
  const damaged = list?.damaged?.length ?? 0;

  const loadProblem = (status: number) =>
    status === 401 || status === 403
      ? t("Earendel refused the request. Reload the window and try again.")
      : status === 404
        ? t("This version of Earendel does not have routines yet.")
        : t("Earendel’s module is not answering.");

  return (
    <PageFrame
      onBack={backToChat}
      title={t("Routines")}
      actions={
        list && (
          <Button variant="primary" onClick={() => setEditing("new")}>
            <Plus size={14} />
            {t("New routine")}
          </Button>
        )
      }
    >
      <p className="mb-5 text-[13.5px] text-muted">{t("Saved requests Arc repeats by itself on your projects, at set times and one at a time. Every run opens as a chat and arrives with the usual notification.")}</p>
      {problem?.kind === "load" && <Notice>{loadProblem(problem.status)}</Notice>}
      {problem?.kind === "action" && <Notice>{failure(lang, problem.reason)}</Notice>}
      {damaged > 0 && <Notice tone="warn">{t(damaged === 1 ? "The routines of 1 project cannot be read: the file is damaged." : "The routines of {n} projects cannot be read: the file is damaged.", { n: damaged })}</Notice>}

      {!list ? (
        problem?.kind !== "load" && (
          <p className="appear-late flex items-center gap-2 py-6 text-[13px] text-muted">
            <Spinner />
            {t("Loading the routines…")}
          </p>
        )
      ) : !routines.length ? (
        <EmptyState icon={<CalendarClock size={22} />} title={t("No routines")}>
          <p>{t("Save a request and choose when to repeat it: for example the tests every morning at 8 or a project check every Friday.")}</p>
          <Button variant="primary" className="mt-4" onClick={() => setEditing("new")}>
            <Plus size={14} />
            {t("Create the first routine")}
          </Button>
        </EmptyState>
      ) : (
        <ul aria-label={t("Routines")} className="space-y-3">
          {routines.map((r) => (
            <Card key={r.id} routine={r} project={projectName(r.project_id)} running={list.running === r.id} onRun={() => act(() => host.run(r.id))} onPause={() => act(() => host.pause(r.id, r.enabled !== false))} onEdit={() => setEditing(r)} onDelete={() => setDeleting(r)} />
          ))}
        </ul>
      )}

      {editing && (
        <RoutineEditor
          routine={editing === "new" ? null : editing}
          projects={projects}
          host={host}
          onClose={() => setEditing(null)}
          onSaved={(saved) => {
            setEditing(null);
            setList((l) => (l ? { ...l, routines: afterSave(l.routines, saved) } : l));
            reload();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("Delete the routine “{name}”?", { name: deleting.name })}
          text={t("Chats it already ran stay in the sidebar.")}
          action={t("Delete")}
          danger
          onConfirm={() => act(() => host.remove(deleting.id))}
          onClose={() => setDeleting(null)}
        />
      )}
    </PageFrame>
  );
}

const OUTCOME_ICONS: Record<string, typeof Clock> = { running: Clock, verified: BadgeCheck, reserved: CircleCheck, answered: CircleCheck, delivered: CircleCheck, stopped: CircleStop, cancelled: CircleStop, unchanged: Equal };

function Card({ routine: r, project, running, onRun, onPause, onEdit, onDelete }: { routine: Routine; project: string; running: boolean; onRun: () => void; onPause: () => void; onEdit: () => void; onDelete: () => void }) {
  const t = useT();
  const lang = useLang();
  const [history, setHistory] = useState(false);
  const enabled = r.enabled !== false;
  const runs = r.history ?? [];
  const next = running ? t("Running now") : r.pending ? t("Queued: starts as soon as Arc is free") : r.next_run ? t("Next: {when}", { when: when(lang, r.next_run) }) : t("No run scheduled");
  const Icon = r.last_run ? (OUTCOME_ICONS[r.last_run.outcome] ?? TriangleAlert) : null;
  return (
    <li aria-label={r.name} className="rounded-xl border border-line bg-raised px-4 py-3.5">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <h3 className="text-[14.5px] font-semibold">{r.name}</h3>
          <p className="text-[12.5px] text-muted">{[r.schedule_text, project].filter(Boolean).join(" · ")}</p>
        </div>
        {!enabled && <Badge>{t("Paused")}</Badge>}
      </div>
      <p className="mt-2 line-clamp-2 text-[13px]">{r.request}</p>
      {r.monitor?.command && <p className="mt-1 font-mono text-[12px] text-muted">{t("Checks: {command}", { command: r.monitor.command })}</p>}
      {r.suggest_pause && <p className="mt-2 text-[12.5px] font-medium text-warn">{t("It failed {n} times in a row: do you want to pause it?", { n: r.failures_in_row ?? 0 })}</p>}
      <p className={cx("mt-2 flex items-center gap-1.5 text-[13px] font-medium", running ? "text-accent" : "text-ink")}>
        {running && <Spinner />}
        {next}
      </p>
      {r.last_run && Icon ? (
        <p className="mt-0.5 flex items-center gap-1.5 text-[12.5px] text-muted">
          <Icon size={13} aria-label={outcomeName(lang, r.last_run.outcome)} />
          {t("Last: {run}", { run: runLine(lang, r.last_run) })}
        </p>
      ) : (
        <p className="mt-0.5 text-[12.5px] text-muted">{t("It has not run yet.")}</p>
      )}
      {history && runs.length > 0 && (
        <ul aria-label={t("History")} className="mt-2 space-y-1 border-l-2 border-line pl-3">
          {[...runs]
            .reverse()
            .slice(0, 10)
            .map((run) => (
              <li key={`${run.due}-${run.started ?? 0}`} className="text-[12px] text-muted">
                {run.session_id ? (
                  <button type="button" onClick={() => navigate(run.session_id!)} className="text-left hover:text-accent hover:underline">
                    {runLine(lang, run)}
                  </button>
                ) : (
                  runLine(lang, run)
                )}
              </li>
            ))}
        </ul>
      )}
      <div className="mt-3 flex flex-wrap items-center gap-1">
        <Button variant="quiet" onClick={onRun} disabled={running || !!r.pending}>
          <Play size={14} />
          {t("Run now")}
        </Button>
        <Button variant="quiet" onClick={onPause}>
          {enabled ? <Pause size={14} /> : <Play size={14} />}
          {enabled ? t("Pause") : t("Resume")}
        </Button>
        <Button variant="quiet" onClick={onEdit}>
          <Pencil size={14} />
          {t("Edit")}
        </Button>
        <Button variant="quiet" onClick={() => setHistory((h) => !h)} disabled={!runs.length} aria-expanded={history}>
          <History size={14} />
          {t("History ({n})", { n: runs.length })}
          <ChevronDown size={13} className={cx("transition-transform", history && "rotate-180")} />
        </Button>
        <Button variant="quiet" onClick={onDelete} className="ml-auto hover:text-bad">
          <Trash2 size={14} />
          {t("Delete")}
        </Button>
      </div>
    </li>
  );
}

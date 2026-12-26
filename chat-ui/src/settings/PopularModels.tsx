import { type ReactNode, useId, useState } from "react";
import { ChevronRight, RefreshCw } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Button, cx, Tabs } from "@/kit";
import { ModelLogo } from "./ModelLogo";
import { modelNotes } from "./modelNotes";
import type { Say } from "./controls";
import { hostSend } from "./host";
import { levelName, type Role } from "./library";
import { fitsRoles, measureBadges, mineDetail, type Mine } from "./modelSearch";
import { parseRanking, rankedGroups, saveRanking, type PopularRepo, type Ranking } from "./popularity";
import { RepoFilesPane, type FileActions } from "./RepoFilesPane";

const bands = [
  { id: "light", label: "Light", hint: "< 8B" },
  { id: "medium", label: "Medium", hint: "8B – < 30B" },
  { id: "heavy", label: "Heavy", hint: "≥ 30B" },
];

function Experiment({ model, band }: { model: PopularRepo; band: string }) {
  const t = useT();
  if (model.kind === "image-text-to-text") return t("Try reading a screenshot with a matching image projector. Compare the details it gets right.");
  if (band === "light") return t("Try sorting short requests. Compare mistakes and time to first reply.");
  if (band === "medium") return t("Try summarizing a long document. Check what it leaves out.");
  return t("Try a change across several files. Compare the tests that pass and the time it takes.");
}

type Props = {
  ranking: Ranking | null;
  onRanking: (r: Ranking) => void;
  band: number;
  onBand: (index: number) => void;
  mine: Mine[];
  onUse: (row: Mine, role: Role) => void;
  actions: FileActions;
  assignment?: { path: string; say: Say; pending?: boolean };
};

/** The same local files and level controls are available from the ranking and manual search. */
function RepositoryCopies({ local, onUse, assignment }: Pick<Props, "onUse" | "assignment"> & { local: Mine[] }) {
  const t = useT();
  const lang = useLang();
  return (
    <>
      {local.map((m) => (
        <div key={m.path} className="space-y-1.5 border-t border-line pt-2 text-[12.5px]">
          <p className="break-all font-medium" title={m.path}>{t("On the Mac")} · {m.file}</p>
          <div className="flex flex-wrap items-center gap-1.5">
            {m.measure ? measureBadges(m.measure, lang).map((b) => <Badge key={b.text} tone={b.tone}>{b.text}</Badge>) : mineDetail(m, lang)}
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {fitsRoles(m.measure).map((role) => (
              <Button key={role} size="sm" disabled={assignment?.pending} onClick={() => onUse(m, role)}>{t("Use for {level}", { level: levelName(role) })}</Button>
            ))}
          </div>
          {assignment?.path === m.path && assignment.say && (
            <p role="status" className={assignment.pending ? "text-muted" : assignment.say.problem ? "text-warn" : "text-ok"}>{assignment.say.text}</p>
          )}
        </div>
      ))}
    </>
  );
}

type RepositoryProps = Pick<Props, "onUse" | "assignment" | "actions" | "mine"> & {
  repo: string;
  rank?: number;
  lead?: number;
  model?: PopularRepo;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
};

/** Keep the family mark distinct from the account that supplies these exact files. */
export function RepositoryRow({ repo, rank, lead, model, open, onToggle, children, mine, onUse, assignment, actions }: RepositoryProps) {
  const t = useT();
  const lang = useLang();
  const id = useId();
  const note = modelNotes.get(repo);
  const [publisher, slug] = repo.split("/") as [string, string];
  const title = note?.name ?? slug.replace(/-GGUF$/i, "").replace(/[-_]/g, " ");
  const local = mine.filter((m) => m.repo === repo);
  return (
    <article aria-label={repo} className="@container text-[12.5px]">
      <button type="button" aria-expanded={open} aria-controls={open ? id : undefined}
        aria-label={rank ? t("View files · {repo}", { repo }) : t("File…")}
        aria-describedby={id + "-summary"} onClick={onToggle}
        className="focus-ring flex min-h-[60px] w-full items-center gap-2 rounded-lg px-1 py-3 text-left transition-colors hover:bg-panel">
        {rank && <span className="w-4 shrink-0 text-center font-medium text-muted tabular-nums">{rank}</span>}
        <ModelLogo model={{ name: note?.name ?? repo }} repo={repo} />
        <span id={id + "-summary"} className="min-w-0 flex-1 [overflow-wrap:anywhere]">
          <span className="flex flex-col gap-x-3 gap-y-0.5 @min-[475px]:flex-row @min-[475px]:items-baseline">
            <span className="mr-auto flex min-w-0 flex-wrap items-baseline gap-x-2">
              <span className="text-[14px] font-semibold">{rank ? title : repo}</span>
              {rank && <span className="text-[12px] text-muted" aria-label={t("Published by {publisher}", { publisher })}>{publisher}</span>}
            </span>
            {model && <span className="shrink-0 text-[12px] font-medium text-muted tabular-nums">
              {t("{n} downloads", { n: model.downloads.toLocaleString(lang) })}
            </span>}
          </span>
          <span className="mt-0.5 block leading-snug text-muted">
            {model && !note && <>
              {model.kind && <><span>{model.kind === "text-generation" ? t("Text generation") : t("Images and text")}</span> · </>}
              {model.architecture && <><span>{model.architecture}</span> · </>}
            </>}
            {children}
          </span>
          {open && lead !== undefined && lead > 0 && <span className="mt-1 block text-[12px] text-muted">
            {t("{n} more downloads than second place", { n: lead.toLocaleString(lang) })}
          </span>}
        </span>
        <ChevronRight size={16} aria-hidden className={cx("shrink-0 text-muted motion-safe:transition-transform", open && "rotate-90")} />
      </button>
      {open && <div id={id} className="pb-3">
        <RepoFilesPane local={local} repo={repo} model={model} actions={actions} />
      </div>}
      {local.length > 0 && <div className="space-y-2 pb-3 @min-[475px]:pl-9">
        <RepositoryCopies local={local} onUse={onUse} assignment={assignment} />
      </div>}
    </article>
  );
}

export function PopularModels({ ranking, onRanking, band, onBand, mine, onUse, actions, assignment }: Props) {
  const t = useT();
  const lang = useLang();
  const [state, setState] = useState<"idle" | "loading" | "error">("idle");
  const tier = bands[band]!.id;
  const [expanded, setExpanded] = useState("");
  const rows = ranking && rankedGroups(ranking)[band];
  const refresh = async () => {
    setState("loading");
    const result = await hostSend("GET", "/models/search?ranking=downloads");
    const next = result.ok && parseRanking(result.value, Date.now());
    if (!next) return setState("error");
    saveRanking(next);
    setExpanded("");
    onRanking(next);
    setState("idle");
  };
  return (
    <section data-setting="popularModels" className="space-y-3 rounded-lg data-[found=true]:bg-accent-soft/60">
      <Tabs compact value={tier} options={bands} onChange={(v) => { onBand(bands.findIndex((b) => b.id === v)); setExpanded(""); }} label={t("Reported GGUF parameters")} />
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 px-1">
        <h2 className="text-[13px] font-semibold">{t("Most downloaded in the last 30 days")}</h2>
        <div className="flex items-center gap-2">
          {ranking && <span className="text-[12px] text-muted">{t("Updated {date}", { date: new Date(ranking.updated).toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" }) })}</span>}
          <Button size="sm" variant={ranking ? "quiet" : "plain"} aria-label={t("Refresh ranking")} disabled={state === "loading"} onClick={() => void refresh()}>
            <RefreshCw size={13} className={state === "loading" ? "motion-safe:animate-spin" : ""} aria-hidden />
            {state === "loading" ? t("Updating…") : t("Refresh")}
          </Button>
        </div>
      </div>
      {state === "error" && <p role="alert" className="text-[13px] text-warn">{t("Could not update the ranking. Try again when online.")}</p>}
      {!ranking ? (
        <div className="rounded-xl border border-line bg-raised p-5 text-[13px]">
          <p className="font-medium">{t("Refresh to fetch the list. The last successful update stays available offline.")}</p>
          <p className="mt-1 text-muted">{t("The bands group models by reported parameters. Earendel checks which levels fit after download.")}</p>
        </div>
      ) : (
        <>
          <div className="divide-y divide-line/55 border-t border-line/55">
            {!rows?.length && <p className="p-4 text-[13px]">{t("No results in this size range.")}</p>}
            {rows?.map((r, i) => {
              const note = modelNotes.get(r.repo);
              return (
                <RepositoryRow key={r.repo} repo={r.repo} rank={i + 1} model={r}
                  lead={i === 0 && rows[1] ? r.downloads - rows[1].downloads : undefined}
                  open={expanded === r.repo} onToggle={() => setExpanded(expanded === r.repo ? "" : r.repo)}
                  mine={mine} onUse={onUse} assignment={assignment} actions={actions}>
                  {note ? t(note.detail) : <Experiment model={r} band={tier} />}
                </RepositoryRow>
              );
            })}
          </div>
          <details className="px-1 text-[12.5px] leading-relaxed text-muted">
            <summary className="focus-ring cursor-pointer font-medium">{t("About this ranking")}</summary>
            <p className="mt-1">{t("All variants count toward the ranking. Check quality and speed on your Mac.")}</p>
            <p className="mt-1">{t("Up to five chat repositories per band from the top 100 GGUF downloads. We omit conflicting size reports. These are ideas to try, not benchmark results.")} {t("The notes summarize the publishers’ model cards and suggest comparisons. Earendel measures fit after download.")}</p>
          </details>
        </>
      )}
    </section>
  );
}

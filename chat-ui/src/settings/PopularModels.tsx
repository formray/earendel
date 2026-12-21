import { useState } from "react";
import { ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Button, Tabs } from "@/kit";
import { modelNotes } from "./modelNotes";
import type { Say } from "./controls";
import { hostSend } from "./host";
import { levelName, type Role } from "./library";
import { fitsRoles, measureBadges, mineDetail, type Mine } from "./modelSearch";
import { parseRanking, rankedGroups, saveRanking, type PopularRepo, type Ranking } from "./popularity";
import { RepoFilesPane, type FileActions } from "./RepoFilesPane";

const bands = [
  { id: "light", label: "Light · < 8B" },
  { id: "medium", label: "Medium · 8B – < 30B" },
  { id: "heavy", label: "Heavy · ≥ 30B" },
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
  assignment?: { path: string; say: Say };
};

/** The same local files and level controls are available from the ranking and manual search. */
export function RepositoryCopies({ local, onUse, assignment }: Pick<Props, "onUse" | "assignment"> & { local: Mine[] }) {
  const t = useT();
  const lang = useLang();
  return (
    <>
      {local.map((m) => (
        <div key={m.path} className="space-y-1.5 border-t border-line pt-2 text-[12.5px]">
          <p className="break-all font-medium" title={m.path}>{t("On the Mac")} · {m.file}</p>
          <div className="flex flex-wrap items-center gap-1.5">
            {m.measure ? measureBadges(m.measure, lang).map((b) => <Badge key={b.text} tone={b.tone}>{b.text}</Badge>) : mineDetail(m, lang)}
            {fitsRoles(m.measure).map((role) => (
              <Button key={role} size="sm" onClick={() => onUse(m, role)}>{t("Use for {level}", { level: levelName(role) })}</Button>
            ))}
          </div>
          {assignment?.path === m.path && assignment.say && (
            <p role="status" className={assignment.say.problem ? "text-warn" : "text-ok"}>{assignment.say.text}</p>
          )}
        </div>
      ))}
    </>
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
    <section data-setting="popularModels" className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold">{t("Most downloaded in the last 30 days")}</h2>
          {ranking && <p className="mt-1 text-[12px] text-muted">{t("Updated {date}", { date: new Date(ranking.updated).toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" }) })}</p>}
        </div>
        <Button size="sm" aria-label={t("Refresh ranking")} disabled={state === "loading"} onClick={() => void refresh()}>
          <RefreshCw size={13} aria-hidden />
          {state === "loading" ? t("Updating…") : t("Refresh")}
        </Button>
      </div>
      {state === "error" && <p role="alert" className="text-[13px] text-warn">{t("Could not update the ranking. Try again when online.")}</p>}
      <Tabs value={tier} options={bands} onChange={(v) => { onBand(bands.findIndex((b) => b.id === v)); setExpanded(""); }} label={t("Reported GGUF parameters")} />
      {!ranking ? (
        <div className="rounded-xl border border-line bg-raised p-5 text-[13px]">
          <p className="font-medium">{t("Refresh to fetch the list. The last successful update stays available offline.")}</p>
          <p className="mt-1 text-muted">{t("The bands group models by reported parameters. Earendel checks which levels fit after download.")}</p>
        </div>
      ) : (
        <>
          <p className="text-[12.5px] text-muted">{t("All variants count toward the ranking. Check quality and speed on your Mac.")}</p>
          <div className="divide-y divide-line rounded-xl border border-line bg-raised">
            {!rows?.length && <p className="p-4 text-[13px]">{t("No results in this size range.")}</p>}
            {rows?.map((r, i) => {
              const note = modelNotes.get(r.repo);
              const publisher = r.repo.split("/")[0]!;
              const open = expanded === r.repo;
              const Toggle = open ? ChevronUp : ChevronDown;
              const lead = i === 0 && rows[1] ? r.downloads - rows[1].downloads : 0;
              const local = mine.filter((m) => m.repo === r.repo);
              return (
                <article key={r.repo} aria-label={r.repo} className="relative space-y-2 py-4 pr-4 pl-11">
                  <div className="flex items-start gap-3">
                    <div className="min-w-0 flex-1">
                      <h3 title={r.repo} className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 text-[14px] font-semibold [overflow-wrap:anywhere]">
                        {note ? <>
                          <span className="absolute left-3.5 flex size-5 items-center justify-center rounded-md bg-panel text-[12px] text-muted tabular-nums">{i + 1}</span>
                          <span>{note.name}</span>
                          <span className="text-[12px] font-normal text-muted" aria-label={t("Published by {publisher}", { publisher })}>{publisher}</span>
                        </> : `${i + 1}. ${r.repo}`}
                      </h3>
                      <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[12px] text-muted">
                        <span className="font-medium tabular-nums">{t("{n} downloads", { n: r.downloads.toLocaleString(lang) })}</span>
                        {!note && r.kind && <span>· {r.kind === "text-generation" ? t("Text generation") : t("Images and text")}</span>}
                        {!note && r.architecture && <span>{r.architecture}</span>}
                        {lead > 0 && <span className="font-medium text-accent">{t("{n} more downloads than second place", { n: lead.toLocaleString(lang) })}</span>}
                      </div>
                    </div>
                    <Button size="sm" className="min-w-[94px]" aria-expanded={open} aria-label={t("View files · {repo}", { repo: r.repo })} onClick={() => setExpanded(open ? "" : r.repo)}>
                      {open ? t("Hide files") : t("View files")} <Toggle size={13} aria-hidden />
                    </Button>
                  </div>
                  <p className="text-[13px] leading-relaxed text-ink/85">{note ? t(note.detail) : <Experiment model={r} band={tier} />}</p>
                  <RepositoryCopies local={local} onUse={onUse} assignment={assignment} />
                  {open && <RepoFilesPane repo={r.repo} model={r} actions={actions} />}
                </article>
              );
            })}
          </div>
          <details className="text-[12.5px] leading-relaxed text-muted">
            <summary className="focus-ring cursor-pointer font-medium">{t("About this ranking")}</summary>
            <p className="mt-1">{t("Up to five chat repositories per band from the top 100 GGUF downloads. We omit conflicting size reports. These are ideas to try, not benchmark results.")} {t("The notes summarize the publishers’ model cards and suggest comparisons. Earendel measures fit after download.")}</p>
          </details>
        </>
      )}
    </section>
  );
}

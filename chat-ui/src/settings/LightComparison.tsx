import { ModelLogo } from "./ModelLogo";
import { useId, useState } from "react";
import { ChartNoAxesColumn, ChevronDown, ChevronRight, History } from "lucide-react";
import { msg, plural, useLang, useT } from "@/i18n/i18n";
import { cx, Tabs } from "@/kit";
import { quantization, type LibraryModel } from "./library";
import { LightAdvice, ModelSources } from "./LightAdvice";
import { lightChat30, type LightChatTrial } from "./lightChat30";
import { lightTrials25, type LightTrial25 } from "./lightTrials25";
import { decimal, memory } from "./units";

// Names can flag a different edition but only the file digest establishes a match.
const family = (name: string) => name.replace(/\s+I?Q\d[\w]*$/i, "").trim().toLowerCase();
const formats = ["Q4_K_M", "Q8_0"] as const;
type Trial = LightChatTrial | LightTrial25;
const precision = (trial: Trial) => trial.quant ?? "Q4_K_M";
const timed = (trial: Trial) => !("commonCount" in trial) || trial.commonCount >= 5;
function speedOrder(a: Trial, b: Trial) {
  if (timed(a) && timed(b)) return a.medianMs - b.medianMs;
  if ("perMinute" in a && "perMinute" in b) return b.perMinute - a.perMinute;
  return 0;
}

// One quantization at a time. Keep E4B (effective size) separate from 4B.
function bySize(trials: Trial[]) {
  const groups = new Map<string, Trial[]>();
  for (const trial of trials) {
    const group = groups.get(trial.size) ?? [];
    group.push(trial);
    groups.set(trial.size, group);
  }
  for (const group of groups.values()) {
    group.sort((a, b) => b.matches - a.matches ||
      speedOrder(a, b) || a.rssGB - b.rssGB);
  }
  const billions = (size: string) => Number.parseFloat(size.replace(/^E/, ""));
  return [...groups].sort(([a], [b]) => billions(a) - billions(b) || a.localeCompare(b));
}

function FileMatch({ trial, models }: { trial: Trial; models: LibraryModel[] }) {
  const t = useT();
  const related = models.filter((m) => family(m.name) === family(trial.name));
  const available = [...new Set(related.map(quantization).filter(Boolean))];
  if (trial.sha256 && models.some((m) => m.offer?.sha256 === trial.sha256)) {
    const others = available.filter((format) => format !== precision(trial));
    return <span className="text-accent">{others.length ? t("Same file · also {format}", { format: others.join(", ") }) : t("Same file")}</span>;
  }
  if (!related.length) return t("Outside library");
  if (related.some((m) => !m.offer?.sha256 && (!quantization(m) || quantization(m) === precision(trial))))
    return t("File unverified");
  return available.length ? t("Other file · {format}", { format: available.join(", ") }) : t("Other file");
}

// The task groups have the same order as LightChatTrial.scores.
const areas = [
  msg("Data extraction"), msg("Calculation"), msg("Logic and constraints"),
  msg("Rewriting"), msg("Structured formats"), msg("CSV attachments"),
];

function BestAreas({ scores }: { scores: number[] }) {
  const t = useT();
  const best = Math.max(...scores);
  if (!best) return t("No correct replies");
  if (best < 3) return t("No area above 2/5");
  const names = areas.filter((_, i) => scores[i] === best).map((name) => t(name));
  if (names.length === areas.length) return t("All six areas · {score}/5", { score: best });
  const more = names.length > 2 ? ` +${names.length - 2}` : "";
  return `${names.slice(0, 2).join(", ")}${more} · ${best}/5`;
}

function AreaScores({ scores }: { scores: number[] }) {
  const t = useT();
  return (
    <dl className="mb-2 grid grid-cols-2 gap-x-5 gap-y-1 text-ink">
      {areas.map((name, i) => (
        <div key={name} className="flex items-baseline justify-between gap-2">
          <dt>{t(name)}</dt>
          <dd className="font-medium tabular-nums">{scores[i]}/5</dd>
        </div>
      ))}
    </dl>
  );
}

function TrialRow({ trial, models, fastest }: { trial: Trial; models: LibraryModel[]; fastest: boolean }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(false);
  const id = useId();
  const total = "scores" in trial ? 30 : trial.total;
  return (
    <>
      <tr className="border-t border-line tabular-nums">
        <th scope="row" className="py-2 pl-3 text-left font-medium">
          <button type="button" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}
            className="focus-ring flex w-full items-center gap-1 rounded text-left font-semibold hover:text-accent">
            <ChevronRight className={cx("shrink-0 text-muted", open && "rotate-90")} size={13} aria-hidden />
            <ModelLogo model={trial} size={16} />
            <span className="[overflow-wrap:anywhere]">{trial.name}</span>
          </button>
          <span className="block pl-[17px] text-[11.5px] font-normal text-muted">
            {"scores" in trial ? <BestAreas scores={trial.scores} /> : <FileMatch trial={trial} models={models} />}
          </span>
          {"templateErrors" in trial && trial.templateErrors > 0 && (
            <span className="block pl-[17px] text-[11.5px] font-medium text-ink">
              {plural(lang, trial.templateErrors, "1 incompatible retry", "{n} incompatible retries")}
            </span>
          )}
        </th>
        <td className="px-2 py-2 text-right font-semibold">
          {trial.matches}/{total}
          <div className="mt-1 h-1 overflow-hidden rounded-full bg-line" aria-hidden>
            <div className="h-full rounded-full bg-accent" style={{ width: `${100 * trial.matches / total}%` }} />
          </div>
        </td>
        <td className="px-2 text-right whitespace-nowrap">
          {"perMinute" in trial && !timed(trial)
            ? decimal(trial.perMinute, 2, lang)
            : decimal(trial.medianMs / 1000, "scores" in trial ? 3 : 2, lang) + " s"}
          {fastest && <span className="block text-[11.5px] font-medium text-accent">{t("Fastest")}</span>}
        </td>
        <td className="pr-3 text-right whitespace-nowrap">{memory(trial.rssGB, lang)}</td>
      </tr>
      {open && (
        <tr id={id} className="bg-panel/70 text-[12px] text-muted">
          <td colSpan={4} className="px-3 py-2">
            {"scores" in trial ? (
              <>
                <div className="mb-2"><ModelSources name={trial.name} quant={trial.quant} /></div>
                <AreaScores scores={trial.scores} />
                {trial.templateErrors > 0 && (
                  <p className="mb-1">{t("The model’s conversation format rejected a retry after a tool error. These tasks count as failed deliveries in Arc.")}</p>
                )}
                <p className="mb-1">{t("Median for all 30 attempts including errors · {time} s · {rate} correct/min", {
                  time: decimal(trial.allMedianMs / 1000, 2, lang), rate: decimal(trial.perMinute, 2, lang),
                })}</p>
                <FileMatch trial={trial} models={models} />
              </>
            ) : <PreviousScores trial={trial} />}
            <p className="mt-1 break-all font-mono text-[11px]">SHA-256 · {trial.sha256}</p>
          </td>
        </tr>
      )}
    </>
  );
}

function PreviousScores({ trial }: { trial: LightTrial25 }) {
  const t = useT();
  const lang = useLang();
  return (
    <>
      <p>{t("Original tasks {original}/12 · New tasks {new}/8", { original: trial.strict, new: trial.matches - trial.strict })}</p>
      <p>{t("Tool calls {tools}/2 · Token limit reached {count}/40 times", { tools: trial.tools, count: trial.truncated })}</p>
      {trial.avoidedTool !== undefined && <p>{trial.avoidedTool ? t("No tool called when prohibited.") : t("Called a tool despite the instruction to answer without one.")}</p>}
      {!!trial.promptTokens && <p>{t("{count} input tokens across 40 requests, including the model’s own template.", { count: trial.promptTokens })}</p>}
      {!!trial.reasoningCount && <p>{t("Reasoning detected in {count}/40 replies despite the off setting.", { count: trial.reasoningCount })}</p>}
      <p>{t("Text model {params}B · {bits} bits per weight", {
        params: decimal(trial.paramsB, 2, lang), bits: decimal(trial.bitsPerWeight, 1, lang),
      })}</p>
    </>
  );
}

function Leaders({ files }: { files: Trial[] }) {
  const t = useT();
  const lang = useLang();
  const rows = files.filter((f): f is LightChatTrial => "perMinute" in f);
  if (rows.length < 2 || !rows.some((r) => r.matches)) return null;
  const best = rows.reduce((a, b) => b.matches > a.matches ||
    (b.matches === a.matches && b.perMinute > a.perMinute) ? b : a);
  const fast = rows.reduce((a, b) => b.perMinute > a.perMinute ||
    (b.perMinute === a.perMinute && b.matches > a.matches) ? b : a);
  return (
    <div role="group" aria-label={t("Across all sizes")}
      className="mx-3 mb-2 grid grid-cols-2 divide-x divide-line rounded-lg bg-panel/70 text-[12px] tabular-nums">
      <div className="px-3 py-2">
        <p className="text-muted">{t("Most correct replies")}</p>
        <p className="mt-0.5 font-semibold">{best.name} · {best.matches}/30</p>
      </div>
      <div className="px-3 py-2">
        <p className="text-muted">{t("Most correct per minute")}</p>
        <p className="mt-0.5 font-semibold">{fast.name} · {decimal(fast.perMinute, 2, lang)}</p>
      </div>
    </div>
  );
}

function Method({ trial }: { trial: Trial }) {
  const t = useT();
  if ("scores" in trial) return (
    <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 px-3 pb-2 text-[12px] text-muted">
      <details className="leading-relaxed open:w-full">
        <summary className="focus-ring cursor-pointer font-medium text-accent">{t("How we compared the files")}</summary>
        <p className="mt-1">{timed(trial)
        ? t("Median over {n}/30 tasks every model got right in this format.", { n: trial.commonCount })
        : t("Only {n}/30 tasks succeeded for all. Correct/min includes time spent on errors.", { n: trial.commonCount })}</p>
        <p className="mt-1">{t("Arc chat in WebKit · M2 Max 64 GB · Local Earendel engine · 32K context · Up to 512 output tokens per call. Reasoning off when supported.")}</p>
        <p className="mt-1">{t("Five tasks per area. Expand a model for all six scores and the exact file tested. These results only describe the tasks shown.")}</p>
        <p className="mt-1">{t("Within each size we sort by correct replies, then speed and RAM. With fewer than five shared successes, we compare correct replies per minute instead of speed.")}</p>
        <p className="mt-1">{t("Time runs from sending the request to the final reply, excluding model loading. The timed tasks can differ by format. RAM is the model server’s peak RSS.")}</p>
      </details>
    </div>
  );
  return (
    <>
      <p className="px-3 pb-2 text-[12.5px]">{t("We compare only models of the same declared size. Each of the 20 tasks counts only if both runs were correct.")}</p>
      <p className="px-3 pb-2 text-[12px] text-muted">{t("Bits per weight can vary within a format. Expand a model for the measured average.")}</p>
      <details className="px-3 pb-3 text-[12px] leading-relaxed text-muted">
        <summary className="focus-ring cursor-pointer font-medium text-accent">{t("How we compared the files")}</summary>
        <p className="mt-1">{t("These short tasks check how well a model follows instructions, including the requested format. They do not measure general intelligence or a full Arc conversation.")}</p>
        <p className="mt-1">{t("Earendel engine · M2 Max 64 GB · 25 Dec 2026. Text only, 32K context, up to 512 output tokens, no MTP or image projector.")}</p>
        <p className="mt-1">{t("E4B means 4 billion effective parameters. Totals can differ within a group. Q4_K_M can include 8-bit weights.")}</p>
        <p className="mt-1">{t("Ties favor lower median time, then lower peak RAM. The median includes all 40 replies after loading. RAM is the sampled peak resident memory of the model server alone.")}</p>
        <p className="mt-1">{t("Tool calls are part of the 20 tasks. The file label compares the tested model with the library by SHA-256. A different file may perform differently.")}</p>
      </details>
    </>
  );
}

/** Separate from the library's fit order and from repository popularity. No model is selected here. */
export function LightComparison({ models, onLocate, initialGuide }: { initialGuide?: boolean; models: LibraryModel[]; onLocate?: (sha: string) => void }) {
  const [active, setActive] = useState<"guide" | "chat" | "archive" | null>(initialGuide ? "guide" : null);
  if (!lightChat30.length && !lightTrials25.length) return null;
  return (
    <div className="divide-y divide-line rounded-xl border border-line bg-raised">
      <LightAdvice models={models} open={active === "guide"} onToggle={() => setActive(active === "guide" ? null : "guide")} onLocate={onLocate} />
      {(["chat", "archive"] as const).map((series) => (
        <Comparison key={series} models={models} chat={series === "chat"} open={active === series}
          onToggle={() => setActive(active === series ? null : series)} />
      ))}
    </div>
  );
}

function Comparison({ models, chat, open, onToggle }: {
  models: LibraryModel[]; chat: boolean; open: boolean; onToggle: () => void;
}) {
  const t = useT();
  const lang = useLang();
  const [selected, setSelected] = useState<typeof formats[number]>("Q4_K_M");
  const id = useId();
  const trials: Trial[] = chat ? lightChat30 : lightTrials25;
  const runs = formats.map((format) => {
    const files = trials.filter((trial) => precision(trial) === format);
    return { id: format, files, label: `${format} · ${plural(lang, files.length, "1 file", "{n} files")}` };
  }).filter((run) => run.files.length);
  const run = runs.find((r) => r.id === selected) ?? runs[0];
  if (!run) return null;
  const names = new Set(trials.map((trial) => trial.name));
  return (
    <div>
      <button type="button" aria-expanded={open} aria-controls={open ? id : undefined} onClick={onToggle}
        className="focus-ring flex w-full items-center gap-2.5 rounded-xl px-3 py-2.5 text-left hover:bg-panel">
        {chat ? <ChartNoAxesColumn size={17} className="shrink-0 text-accent" aria-hidden />
          : <History size={15} className="shrink-0 text-muted" aria-hidden />}
        <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3">
          <span className={chat ? "text-[13px] font-semibold" : "text-[12px] font-medium text-muted"}>
            {chat ? t("Light · 30 tasks in Arc chat") : t("Earlier results · 20 tasks · 25 Dec 2026")}
          </span>
          <span className="text-[12px] text-muted">
            {chat ? plural(lang, names.size, "1 model", "{n} models") + " · " + runs.map((r) => r.id).join(" / ")
              : t("Compare {n} Light models", { n: names.size })}
          </span>
        </span>
        <ChevronDown size={14} className={cx("shrink-0 text-muted", open && "rotate-180")} aria-hidden />
      </button>
      {open && (
        <div id={id}>
          {runs.length > 1 && (
            <div className="px-3 pb-2">
              <Tabs value={run.id} options={runs} onChange={setSelected} label={t("Quantization")} />
            </div>
          )}
          {chat && <Leaders files={run.files} />}
          <Method trial={run.files[0]!} />
          <div className="overflow-x-auto rounded-b-xl">
            <table key={run.id} aria-label={chat ? t("Light chat results at {format}", { format: run.id }) : t("Light results at {format}", { format: run.id })} className="w-full min-w-[428px] text-[12.5px]">
              <thead className="bg-panel/60 text-right text-[12px] text-muted">
                <tr>
                  <th scope="col" className="px-3 py-2 text-left">{chat ? t("Model and best areas") : t("Model")}</th>
                  <th scope="col" className="w-[82px] px-2 py-2">{t("Correct")}</th>
                  <th scope="col" className="w-[84px] px-2 py-2">{timed(run.files[0]!) ? t("Median time") : t("Correct/min")}</th>
                  <th scope="col" className="w-[82px] py-2 pr-3">{t("Peak RAM")}</th>
                </tr>
              </thead>
              {bySize(run.files).map(([size, group]) => {
                const bestTime = chat && group.length > 1 && group.every(timed) ? Math.min(...group.map((f) => f.medianMs)) : null;
                return (
                  <tbody key={size}>
                    <tr className="border-t border-line bg-panel/70">
                      <th scope="rowgroup" colSpan={4} className="px-3 py-1.5 text-left text-[12px] font-semibold text-muted">
                        {[size, size.startsWith("E") && t("Effective parameters"), group.length === 1 && t("Single model · no ranking")].filter(Boolean).join(" · ")}
                      </th>
                    </tr>
                    {group.map((trial) => (
                      <TrialRow key={trial.sha256} trial={trial} models={models} fastest={trial.medianMs === bestTime} />
                    ))}
                  </tbody>
                );
              })}
            </table>
          </div>
        </div>
      )}
    </div>
  );
}

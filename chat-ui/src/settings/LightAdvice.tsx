import { ModelLogo } from "./ModelLogo";
import { useId, useState } from "react";
import { ArrowDown, ChevronDown, ChevronRight, Compass, ExternalLink, Image } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { cx, Tabs } from "@/kit";
import { fits, type LibraryModel } from "./library";
import { profileFor, rankLight } from "./lightProfiles";
import type { LightChatTrial } from "./lightChat30";
import { openLink } from "./shell";
import { decimal, memory } from "./units";

export function ModelSources({ name, quant }: { name: string; quant?: string }) {
  const t = useT();
  const item = profileFor(name, quant);
  if (!item) return null;
  const links = [{ title: item.publisher, url: item.url }, ...(item.reading ? [item.reading] : [])];
  return (
    <div className="space-y-1.5">
      <p className="text-ink">{t(item.example)}</p>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="text-muted">{t("Suggested uses")}</span>
        {links.map(({ title, url }) => (
          <button key={url} type="button" className="focus-ring inline-flex items-center gap-1 rounded text-accent hover:underline"
            onClick={() => openLink(url)}>
            {title}<ExternalLink size={11} aria-hidden />
          </button>
        ))}
      </div>
    </div>
  );
}

function GuideRow({ item, place, divider, highlight, model, onLocate }: {
  item: ReturnType<typeof rankLight>[number]; place: number; divider: boolean; highlight?: string; model?: LibraryModel; onLocate?: (sha: string) => void;
}) {
  const { trial, csv, points, recommended } = item;
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(false);
  const id = useId();
  const topic = profileFor(trial.name, trial.quant);
  const status = !model ? t("Outside catalog") : fits(model) === false ? t("Does not fit")
    : model.offer?.publisherState === "error" ? t("Check file") : undefined;
  return (
    <li className={cx("border-t border-line", open && "bg-panel/60")}>
      {divider && <p className="bg-panel px-3 py-1.5 text-[12px] font-medium text-muted">{t("Below 18/30 · for comparison")}</p>}
      <button type="button" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}
        className="focus-ring flex w-full items-center gap-2.5 px-3 py-2.5 text-left hover:bg-panel">
        <span className={cx("flex size-6 shrink-0 items-center justify-center rounded-full text-[12px] font-semibold tabular-nums",
          recommended ? "bg-accent-soft text-accent" : "text-muted")}>{place}</span>
        <ModelLogo model={trial} size={19} />
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="font-semibold">{trial.name}</span>
            {highlight && <span className="text-[11.5px] font-medium text-accent">{highlight}</span>}
            {status && <span className="text-[11.5px] text-muted">{status}</span>}
          </span>
          {topic && <span className="block text-[12px] text-muted">{t(topic.use)}</span>}
        </span>
        <span className="text-right tabular-nums">
          <span className="block font-semibold">{decimal(points, 1, lang)}<span className="text-[11.5px] font-normal text-muted"> / 100</span></span>
          <span className="text-[11.5px] text-muted">{t("{n}/30 correct", { n: trial.matches })}</span>
        </span>
        <ChevronRight className={cx("shrink-0 text-muted", open && "rotate-90")} size={14} aria-hidden />
      </button>
      {open && (
        <div id={id} className="space-y-2.5 pb-3 pl-[46px] pr-4 text-[12px] leading-relaxed">
          <ModelSources name={trial.name} quant={trial.quant} />
          <div className="border-t border-line pt-2">
            <p className="font-medium">{t("In Arc · {format}", { format: trial.quant })}</p>
            <p className="tabular-nums text-muted">{t("{time} s median · {ram} peak · {n}/5 CSV files in the requested format", {
              time: decimal(trial.allMedianMs / 1000, 2, lang), ram: memory(trial.rssGB, lang), n: csv,
            })}</p>
            {model && onLocate && (
              <button type="button" onClick={() => onLocate(trial.sha256)}
                className="focus-ring mt-2 inline-flex items-center gap-1 rounded font-medium text-accent hover:underline">
                {t("Show in library")}<ArrowDown size={12} aria-hidden />
              </button>
            )}
          </div>
        </div>
      )}
    </li>
  );
}

type Props = { models: LibraryModel[]; onLocate?: (sha: string) => void };

export function LightAdvice({ models, open, onToggle, onLocate }: Props & { open: boolean; onToggle: () => void }) {
  const t = useT();
  const [selected, setSelected] = useState<LightChatTrial["quant"]>("Q4_K_M");
  const id = useId();
  const files = rankLight(selected);
  if (!files.length) return null;
  const mostCorrect = Math.max(...files.map(r => r.trial.matches));
  const fastest = Math.max(...files.map(r => r.trial.perMinute));
  const match = (trial: LightChatTrial) => models.find(m => m.role === "Light" && m.offer?.sha256 === trial.sha256);
  const gemma = rankLight("Q8_0").find(r => r.trial.name === "Gemma 4 E4B")?.trial;
  const general = gemma && match(gemma);
  return (
    <div className="text-[13px]">
      <button type="button" className="focus-ring flex w-full items-center gap-2.5 rounded-xl px-3 py-3 text-left hover:bg-panel"
        aria-expanded={open} aria-controls={open ? id : undefined} onClick={onToggle}>
        <Compass size={17} className="shrink-0 text-accent" aria-hidden />
        <span className="flex-1 font-semibold">{t("Choosing a Light model")}</span>
        <span className="text-[12px] text-muted">{t("Uses and recommendations")}</span>
        <ChevronDown size={15} className={cx("shrink-0 text-muted", open && "rotate-180")} aria-hidden />
      </button>
      {open && <div id={id}>
        {gemma && general && fits(general) === true && (
          <div className="mx-3 mb-3 flex items-center gap-2.5 rounded-lg bg-accent-soft/60 px-3 py-2.5">
            <Image size={17} className="shrink-0 text-accent" aria-hidden />
            <div className="flex-1">
              <p className="font-semibold">{t("Text and images · Gemma 4 E4B Q8")}</p>
              <p className="text-[12px] text-muted">{t("Arc’s default for everyday chat and screenshots.")}</p>
            </div>
            {onLocate && <button type="button" onClick={() => onLocate(gemma.sha256)}
              className="focus-ring rounded text-[12px] font-medium text-accent hover:underline">{t("View model")}</button>}
          </div>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2 px-3 pb-1">
          <div>
            <h3 className="font-semibold">{t("Text ranking")}</h3>
            <p className="text-[11.5px] text-muted">{t("All sizes · 30 tasks per file")}</p>
          </div>
          <Tabs value={selected} options={[{ id: "Q4_K_M", label: "Q4_K_M" }, { id: "Q8_0", label: "Q8_0" }]}
            onChange={setSelected} label={t("Ranking format")} />
        </div>
        <details className="px-3 pb-2 text-[12px] leading-relaxed text-muted">
          <summary className="focus-ring cursor-pointer font-medium text-accent">{t("How to read this ranking")}</summary>
          <p className="mt-1">{t("Use cases come from publishers and technical reviews. The estimated score uses one text run on a 64 GB M2 Max. Images and devices were not tested.")}</p>
          <p className="mt-1">{t("40% correct replies, 10% CSV delivery, 25% memory, 25% speed. CSV delivery counts the name and structure. Correctness also checks the values.")}</p>
          <p className="mt-1">{t("Full credit up to 4 GiB and 2 s, decreasing linearly to zero at 10 GiB and 8 s. We use peak server memory and median time including errors. Model loading is excluded.")}</p>
          <p className="mt-1">{t("Files with fewer than 18 correct replies come last. Within each group, higher scores come first. Small differences may change on another run.")}</p>
        </details>
        <ol aria-label={t("Light recommendations")}>
          {files.map((item, index) => (
            <GuideRow key={item.trial.sha256} item={item} place={index + 1}
              divider={!item.recommended && files[index - 1]?.recommended !== false}
              highlight={item.trial.matches === mostCorrect ? t("Most correct replies")
                : item.trial.perMinute === fastest ? t("Most correct per minute") : undefined}
              model={match(item.trial)} onLocate={onLocate} />
          ))}
        </ol>
      </div>}
    </div>
  );
}

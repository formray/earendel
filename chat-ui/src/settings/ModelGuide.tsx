import { useId, useState } from "react";
import { Check, ChevronDown, CodeXml, FileText, Image, MessageSquareText, Pencil, Table2 } from "lucide-react";
import { msg, useLang, useT } from "@/i18n/i18n";
import { Button, cx } from "@/kit";
import { shortQuant } from "@/ui/modelLabel";
import { actionTitle, downloading, fits, levelName, offerState, quantization, target, unplugged, type LibraryModel } from "./library";
import { ModelLogo } from "./ModelLogo";
import type { RowState } from "./LibraryTable";
import type { LibraryActions } from "./useModelLibrary";

// File order expresses editorial preferences, not scores. In particular Gemma Q4
// and Q8 have different capabilities. The catalog decides availability and fit.
const gemma = "gemma-4-E4B-it-Q8_0.gguf";
const gemmaText = "gemma-4-E4B-it-Q4_K_M.gguf";
const ministral = "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf";
const activities = [
  { id: "table", icon: Table2, name: msg("Extract data"), hint: msg("Turn lists and notes into tidy tables."),
    files: ["NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf", gemma, gemmaText] },
  { id: "pen", icon: Pencil, name: msg("Rewrite text"), hint: msg("Improve short emails and notes."),
    files: [gemmaText, gemma, ministral] },
  { id: "photo", icon: Image, name: msg("Read images"), hint: msg("Understand a screenshot or read an error message."),
    files: [gemma, ministral, "gemma-4-12b-it-Q8_0.gguf"] },
  { id: "paper", icon: FileText, name: msg("Study documents"), hint: msg("Summarize long texts and compare sources."),
    files: ["Inkling-2-Mini-Q8_0.gguf", "granite-4.2-8b-Q4_K_M.gguf"] },
  { id: "code", icon: CodeXml, name: msg("Write code"), hint: msg("Build, fix and test a project."),
    files: ["Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf", "Qwen3.6-35B-A3B-Q8_0.gguf"] },
  { id: "chat", icon: MessageSquareText, name: msg("Create dialogue"), hint: msg("Write lines for video game characters."),
    files: ["Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf", "Qwen3-8B-Q4_K_M.gguf"] },
] as const;
type Activity = (typeof activities)[number];

function recommend(task: Activity, models: LibraryModel[], state: RowState) {
  for (const file of task.files) {
    const model = models.find((m) => m.id === file);
    if (!model || fits(model) !== true || unplugged(model)) continue;
    const o = model.offer;
    if (task.id === "photo" && (!o?.vision || (o.installed && !o.mmprojPath && !o.arcLevel))) continue;
    // Some built-in models (such as Qwen4) have no assignable offer.
    if (!o) {
      if (state.selected[model.role] === file && state.onDisk.has(file)) return model;
      continue;
    }
    if (!o.sha256 || o.fits === false) continue;
    if (o.installed && !o.path && !o.arcLevel && !o.publisher) continue;
    return model;
  }
}

function GuideAction({ model, state, actions }: { model: LibraryModel; state: RowState; actions: LibraryActions }) {
  const t = useT();
  const lang = useLang();
  const o = model.offer;
  if (o && !o.publisher && downloading(o)) return (
    <div className="flex flex-wrap items-center justify-center gap-1">
      <span>{offerState(o, null, lang)}</span>
      <Button variant="quiet" size="sm" onClick={() => void actions.cancel(model)}>{t("Cancel")}</Button>
    </div>
  );
  if (o?.publisher && o.publisherState !== "ready") {
    if (o.publisherState === "error") return <span className="text-warn">{t("Check failed")}</span>;
    if (o.publisherState) return <span>{o.publisherState === "pending" ? t("Downloading…") : t("Checking…")}</span>;
    return <Button variant="primary" onClick={() => actions.select(model)}>{t("Review file")}</Button>;
  }
  if (state.selected[model.role] === model.id) return (
    <span className="inline-flex min-h-8 items-center gap-1.5 font-semibold text-accent">
      <Check size={16} aria-hidden />{t("Selected for {level}", { level: model.role })}
    </span>
  );
  if (!o) return null;
  const title = actionTitle(o, lang) ?? t("Use as {level}", { level: levelName(target(o)) });
  return (
    <>
      {o.download?.state === "failed" && <span className="text-warn">{t("Download failed")}</span>}
      <Button variant="primary" onClick={() => actions.select(model)}>{title}</Button>
    </>
  );
}

export function ModelGuide({ models, state, actions, onDetails }: {
  models: LibraryModel[];
  state: RowState;
  actions: LibraryActions;
  onDetails: (model: LibraryModel) => void;
}) {
  const t = useT();
  const panel = useId();
  const [task, setTask] = useState<Activity>(activities[0]);
  const model = recommend(task, models, state);
  const rawQuant = model && quantization(model);
  const quant = rawQuant === "Q4_K_M" ? "Q4" : shortQuant(rawQuant);
  const title = model && rawQuant && model.name.endsWith(" " + rawQuant) ? model.name.slice(0, -rawQuant.length - 1) : model?.name;
  return (
    <div className="@container">
      <div className="grid gap-3.5 text-[13px] @min-[426px]:min-h-[251px] @min-[426px]:grid-cols-[37%_minmax(0,1fr)] @min-[426px]:gap-0">
        <div role="group" aria-label={t("Activities")} className="hidden flex-col gap-[3px] py-1 pr-2.5 @min-[426px]:flex @min-[571px]:pr-[19px]">
          {activities.map((item) => (
            <button type="button" key={item.id} aria-pressed={item === task} aria-controls={panel}
              onClick={() => setTask(item)}
              className={cx("focus-ring flex flex-1 items-center gap-2 rounded-lg px-2 py-2 text-left @min-[571px]:gap-[11px] @min-[571px]:px-[11px]",
                item === task ? "bg-accent-soft font-semibold text-accent" : "font-medium hover:bg-panel")}>
              <item.icon size={17} className={cx("shrink-0", item !== task && "text-muted")} aria-hidden />
              {t(item.name)}
            </button>
          ))}
        </div>
        <label className="relative flex items-center rounded-lg bg-accent-soft text-accent @min-[426px]:hidden">
          <task.icon className="pointer-events-none absolute left-3" size={18} aria-hidden />
          <select className="focus-ring h-11 w-full appearance-none rounded-lg bg-transparent px-10 text-[14px] font-semibold"
            aria-label={t("Activities")} aria-controls={panel} value={task.id}
            onChange={(e) => setTask(activities.find((x) => x.id === e.target.value) ?? task)}>
            {activities.map((item) => <option key={item.id} value={item.id}>{t(item.name)}</option>)}
          </select>
          <ChevronDown className="pointer-events-none absolute right-3" size={18} aria-hidden />
        </label>
        <div id={panel} aria-live="polite" className="flex min-w-0 flex-col items-center justify-center gap-[7px] border-line text-center @min-[426px]:border-l @min-[426px]:pl-3 @min-[571px]:pl-5">
          <svg className="mb-1 h-[78px] w-[126px]" viewBox="0 0 138 80" aria-hidden>
            <ellipse cx="70" cy="70" rx="40" ry="3" fill="#64939c" opacity=".17" />
            <g stroke="#245469" strokeLinejoin="round" strokeLinecap="round" strokeWidth="1.8">{pictures[task.id]}</g>
          </svg>
          {model ? (
            <>
              <div className="flex max-w-full items-center justify-center gap-2">
                <ModelLogo model={model} />
                <h3 className="min-w-0 text-[18px] leading-tight font-semibold tracking-tight [overflow-wrap:anywhere] @min-[571px]:text-[20px]">
                  {title}{quant && <span className="ml-1 text-[11px] font-medium tracking-normal text-muted">{quant}</span>}
                </h3>
              </div>
              <p className="max-w-[32ch] text-balance text-muted">{t(task.hint)}</p>
              <div className="mt-2 flex max-w-full flex-col items-center gap-1">
                <GuideAction model={model} state={state} actions={actions} />
                {model.note && <p className={cx("text-balance [overflow-wrap:anywhere]", model.note.problem ? "text-warn" : "text-ok")}>{model.note.text}</p>}
                <Button variant="quiet" onClick={() => onDetails(model)}><span className="text-accent">{t("Details")}</span></Button>
              </div>
            </>
          ) : <p className="text-balance text-muted">{t("No compatible model for this activity.")}</p>}
        </div>
      </div>
    </div>
  );
}

const pictures = {
  table: (
    <>
      <rect x="35" y="12" width="72" height="52" rx="6" fill="#e1f3fc" />
      <path d="M35 27h72M35 39h72M35 51h72M59 27v37M84 27v37" />
      <path d="M43 20h15M66 33h9M66 45h9M91 57h8" />
      <rect x="38" y="30" width="18" height="6" rx="2" fill="#7dc7d4" stroke="none" />
      <circle cx="103" cy="58" r="13" fill="#175770" stroke="#fff" />
      <path d="m97 58 4 4 8-8" stroke="#fff" strokeWidth="2.4" />
    </>
  ),
  pen: (
    <>
      <rect x="40" y="6" width="51" height="64" rx="5" fill="#f3fbff" />
      <path d="M50 20h23M50 29h32M50 38h21M50 47h14M50 56h18" />
      <path d="m72 61 4-13 30-32q6-5 10 1t-2 9L84 57Z" fill="#77c6d7" />
      <path d="m76 48 8 9M100 23l10 8M72 61l7-2-5-5Z" fill="#234956" />
    </>
  ),
  paper: (
    <>
      <g transform="rotate(12 76 41)">
        <rect x="57" y="10" width="47" height="56" rx="5" fill="#acd5ee" />
      </g>
      <rect x="35" y="7" width="51" height="62" rx="5" fill="#edfbff" />
      <path d="M44 21h14M44 32h32M44 41h30M44 50h23" />
      <circle cx="84" cy="46" r="15" fill="#bae6ed" fillOpacity=".92" />
      <path d="m95 57 13 13" strokeWidth="6" />
      <path d="M77 46h13M77 51h8" />
    </>
  ),
  code: (
    <>
      <rect x="24" y="9" width="90" height="59" rx="8" fill="#d2ebf5" />
      <path d="M24 24h90" />
      <path d="M33 17h1M39 17h1M45 17h1" strokeWidth="3" />
      <path d="M53 36 42 46 53 56M84 36l11 10-11 10M72 32 64 60" fill="none" strokeWidth="3.3" />
    </>
  ),
  photo: (
    <>
      <g transform="rotate(-10 64 35)">
        <rect x="26" y="11" width="74" height="60" rx="6" fill="#9dd4e0" />
      </g>
      <g transform="rotate(7 80 37)">
        <rect x="40" y="9" width="72" height="57" rx="5" fill="#f2fbff" />
        <rect x="46" y="15" width="60" height="40" rx="2" fill="#c4e7f2" />
        <circle cx="91" cy="25" r="5" fill="#fff" />
        <path d="m46 48 16-17 17 17 10-11 17 14v4H46Z" fill="#5cabb7" />
      </g>
    </>
  ),
  chat: (
    <>
      <path d="M31 9h42q9 0 9 9v18q0 9-9 9H47L30 58V45q-9 0-9-9V18q0-9 10-9Z" fill="#d5ecfa" />
      <path d="M35 22h33M35 31h17" />
      <path d="M66 30h43q8 0 8 9v13q0 8-8 8h-3v11L91 60H66q-8 0-8-8V39q0-9 8-9Z" fill="#82cccf" />
      <path d="M76 45h1M87 45h1M98 45h1" strokeWidth="4" />
    </>
  ),
};

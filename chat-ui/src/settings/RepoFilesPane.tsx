import { useEffect, useId, useState } from "react";
import { ArrowDownToLine, ArrowUpRight, Check, ChevronRight, Image as ImageIcon, Star } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, cx, Select, Switch } from "@/kit";
import { hostSend } from "./host";
import type { Machine } from "./machine";
import { downloadTitle, filesPath, parseFiles, type RepoFiles, type Mine } from "./modelSearch";
import type { PopularRepo } from "./popularity";
import { openLink } from "./shell";
import { size } from "./units";
import { editions, profiles, resourceNote, suggested, imageChoice } from "./variantGuide";

export type FileActions = {
  onDownload: (files: RepoFiles, file: string) => void;
  started: Record<string, boolean>;
  onCheck: () => void;
  machine?: Machine | null;
  issues?: Record<string, string>;
  progress?: Record<string, { label: string; percent?: number; projector?: string }>;
  cancel?: (repo: string, file: string) => void;
};

type Props = { repo: string; actions: FileActions; model?: PopularRepo; local?: Mine[] };
export function RepoFilesPane(props: Props) {
  return <Listing key={props.repo} {...props} />;
}

function Listing({ repo, actions, model, local }: Props) {
  const t = useT();
  const [files, setFiles] = useState<RepoFiles | null>();
  useEffect(() => {
    let current = true;
    void hostSend("GET", filesPath(repo)).then((r) => {
      if (current) setFiles(r.ok ? parseFiles(repo, r.value) : null);
    });
    return () => { current = false; };
  }, [repo]);
  return (
    <div className="@container space-y-3 rounded-xl bg-panel/70 p-3.5 text-[12.5px]">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-[13px] font-semibold">{t("Choose a version")}</h3>
        <button type="button" className="focus-ring inline-flex items-center gap-1 rounded text-muted hover:text-ink hover:underline" onClick={() => openLink(`https://huggingface.co/${repo}`)}>
          {t("View repository")} <ArrowUpRight size={13} aria-hidden />
        </button>
      </div>
      {files === undefined ? <p role="status">{t("Loading files…")}</p> : !files ? (
        <p role="alert" className="text-warn">{t("Could not load files. Check your connection and try again.")}</p>
      ) : !files.files.length ? (
        <p>{t("No complete model with verified GGUF files is available here.")}</p>
      ) : <Versions files={files} actions={actions} model={model} local={local} />}
    </div>
  );
}

type Loaded = Omit<Props, "repo"> & { files: RepoFiles };
function Versions({ files, actions, model, local = [] }: Loaded) {
  const t = useT();
  const lang = useLang();
  const id = useId();
  const groups = editions(files.files);
  const mac = actions.machine ?? null;
  const same = (m: Mine, file: string, hash: string) => m.file === file.split("/").pop() && m.sha256 === hash;
  const [initial] = useState(() => {
    const active = files.files.find(f => actions.started[`${files.repo}/${f.file}`]);
    const copies = files.files.filter(f => local.some(m => same(m, f.file, f.sha256)));
    const file = active ?? (copies.length === 1 ? copies[0] : undefined);
    const copy = file && local.find(m => same(m, file.file, file.sha256));
    const imageFile = active ? actions.progress?.[`${files.repo}/${active.file}`]?.projector : copy?.mmprojPath?.split("/").pop();
    const picture = files.projectors.find(p => p.file === imageFile);
    return { file, picture };
  });
  const [edition, setEdition] = useState(() => initial.file ? groups.findIndex(g => g.options.some(o => o.model === initial.file)) : groups.length === 1 ? 0 : -1);
  const group = groups[edition];
  const rows = group ? profiles(group.options) : [];
  const single = files.files.length === 1;
  const [advanced, expand] = useState(!single && !groups.length);
  const [projector, setProjector] = useState(initial.picture?.file ?? "");
  const [variant, setVariant] = useState(() => {
    if (initial.file) return initial.file.file;
    if (single) return files.files[0]!.file;
    return suggested(rows, mac, 0)?.model.file ?? (!mac?.budgetGB ? rows.find(r => r.kind === "balanced")?.model.file : undefined) ?? "";
  });
  const selected = files.files.find(f => f.file === variant);
  const extra = files.projectors.find(p => p.file === projector);
  const best = suggested(rows, mac, extra?.size_bytes ?? 0);
  const pictures = group || single ? imageChoice(files.projectors, group?.name ?? "", groups.length > 1) : undefined;
  const total = (selected?.size ?? 0) + (extra?.size_bytes ?? 0);
  const note = selected && resourceNote(mac, total);
  const key = `${files.repo}/${variant}`;
  const pending = !!actions.started[key];
  const issue = actions.issues?.[key];
  const installed = selected && local.some(m => same(m, selected.file, selected.sha256) &&
    (m.mmprojPath?.split("/").pop() ?? "") === projector);
  const names = files.files.map(f => f.file);
  const prefix = names[0]!.split("-").slice(0, -1);
  while (prefix.length && !names.every(n => n.startsWith(prefix.join("-") + "-"))) prefix.pop();
  const cut = prefix.length ? prefix.join("-").length + 1 : 0;
  const optionName = (file: string) => {
    const name = file.slice(cut, -5).replace(/-00001-of-\d{5}$/, "");
    const current = group?.options.find(o => o.model.file === file);
    if (!current || groups.length > 1 || group?.options.filter(o => o.quant === current.quant).length !== 1) return name;
    return current.quant;
  };
  const manual = (file: string) => {
    const next = groups.findIndex(g => g.options.some(o => o.model.file === file));
    if (next !== edition || next < 0) setProjector("");
    setEdition(next);
    setVariant(file);
  };
  const labels = { compact: t("Compact"), balanced: t("Balanced"), quality: t("High quality") };
  return (
    <>
      {groups.length > 1 && <Select wide disabled={pending} label={t("Model edition")} value={edition}
        options={[{ id: -1, label: t("Choose a model edition") }, ...groups.map((g, i) => ({ id: i, label: g.name || files.repo }))]}
        onChange={(i) => {
          setProjector("");
          setEdition(i);
          const choices = profiles(groups[i]?.options ?? []);
          setVariant(suggested(choices, mac, 0)?.model.file ?? "");
        }} />}
      {single ? <p className="break-all font-medium">{variant}</p> : !!rows.length && (
        <fieldset disabled={pending} className={cx("grid min-w-0 gap-2", rows.length === 3 ? "@min-[446px]:grid-cols-3" : rows.length === 2 && "@min-[330px]:grid-cols-2")}>
          <legend className="sr-only">{t("Model variant")}</legend>
          {rows.map(({ model: item, kind, quant }) => {
            const checked = item.file === variant;
            return (
              <label key={item.file} className={cx("relative flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 rounded-[10px] border px-3 py-2.5 focus-within:ring-2 focus-within:ring-accent/70",
                pending ? "cursor-default" : "cursor-pointer transition-colors", checked ? "border-accent/70 bg-accent-soft/50" : "border-edge bg-raised hover:border-accent/60")}>
                <input type="radio" name={id} className="sr-only" checked={checked} value={item.file} onChange={() => setVariant(item.file)} />
                <span className={cx("grid size-3.5 shrink-0 place-items-center rounded-full border", checked ? "border-fill bg-fill text-white" : "border-edge")}>
                  {checked && <Check size={10} strokeWidth={3} aria-hidden />}
                </span>
                <span className="mr-auto text-[13px] font-semibold">{labels[kind]}</span>
                {best?.model.file === item.file && <span title={t("Recommended")}><Star size={13} className="text-accent" fill="currentColor" role="img" aria-label={t("Recommended")} /></span>}
                <span className="flex flex-wrap items-center gap-x-1.5 text-[12px] text-muted tabular-nums @min-[446px]:w-full @min-[446px]:pl-[22px]">
                  <span>{size(item.size, lang)}</span><span>·</span><span>{quant}</span>
                </span>

              </label>
            );
          })}
        </fieldset>
      )}
      {!single && selected && !rows.some(r => r.model === selected) && !advanced && <p className="break-all">{selected.file}</p>}
      {pictures && <div className="flex flex-wrap items-center gap-2 px-0.5">
        <ImageIcon size={15} className="text-muted" aria-hidden />
        <span className="mr-auto font-medium">{t("Image understanding")}</span>
        <span className="text-muted tabular-nums">+{size((extra ?? pictures).size_bytes!, lang)}</span>
        <Switch label={t("Image understanding")} disabled={pending || !selected} checked={!!extra}
          onChange={on => setProjector(on ? pictures.file : "")} />
      </div>}
      {!pictures && !!files.projectors.length && selected && <p className="text-muted">{extra ? extra.file : t("Choose the matching image file in Advanced options.")}</p>}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2.5">
        <button type="button" className="focus-ring flex min-h-8 items-center gap-1 rounded font-medium text-muted hover:text-ink"
          aria-expanded={advanced} aria-controls={advanced ? id : undefined} onClick={() => expand(!advanced)}>
          <ChevronRight size={14} className={cx(advanced && "rotate-90")} aria-hidden />{t("Advanced options")}
        </button>
        {pending && (actions.cancel ? <Button size="sm" onClick={() => actions.cancel?.(files.repo, variant)}>{t("Cancel download")}</Button>
          : <Button size="sm" onClick={actions.onCheck}>{t("Check downloads")}</Button>)}
        <Button variant="primary" disabled={!selected || pending || installed || note === "disk"}
          onClick={() => selected && actions.onDownload({ ...files, projectors: extra ? [extra] : [] }, selected.file)}>
          {installed ? <Check size={14} aria-hidden /> : <ArrowDownToLine size={14} aria-hidden />}
          {pending ? t("Downloading…") : installed ? t("On the Mac") : selected ? downloadTitle(total, lang) : t("Download")}
        </Button>
      </div>
      {pending && actions.progress?.[key] && <progress className="block h-1 w-full accent-accent" max={100}
        value={actions.progress[key].percent} aria-label={actions.progress[key].label} />}
      {issue && <p role="alert" className="text-warn [overflow-wrap:anywhere]">{issue}</p>}
      {note && !installed && !pending && <p role="status" className="text-warn">{note === "disk" ? t("Not enough disk space for this download.")
        : note === "budget" ? t("This file exceeds the model memory budget on this Mac.")
        : note === "tight" ? t("Little memory left for context. Try a smaller version.") : t("Available memory is low. Close other apps before loading.")}</p>}
      {!installed && !issue && !note && !pending && <p className="text-[12px] text-muted">
        {selected?.parts && t("{n} parts downloaded together.", { n: selected.parts.length }) + " "}
        {t("After download, choose a level that fits your Mac.")}
      </p>}
      {advanced && <div id={id} className="space-y-2 border-t border-line pt-3">
        <div className={cx("grid gap-3", !single && !!files.projectors.length && "@min-[460px]:grid-cols-2")}>
          {!single && <div className="min-w-0 space-y-1">
            <p className="font-medium">{t("Model variant")}</p>
            <Select wide value={variant} disabled={pending} label={t("Model variant")} onChange={manual} options={[
              { id: "", label: t("Choose a variant") },
              ...files.files.map(f => ({ id: f.file, label: `${optionName(f.file)} · ${size(f.size, lang)}` })),
            ]} />
          </div>}
          {!!files.projectors.length && <div className="min-w-0 space-y-1">
            <p className="font-medium">{t("Image projector")}</p>
            <Select wide value={projector} disabled={pending || !selected} label={t("Image projector")} onChange={setProjector} options={[
              { id: "", label: t("Model only") },
              ...files.projectors.map(p => ({ id: p.file, label: `${p.file} · +${size(p.size_bytes!, lang)}` })),
            ]} />
          </div>}
        </div>
        {files.incomplete && <p className="text-warn">{t("Incomplete or unsupported sets of files are hidden.")}</p>}
        <p className="text-muted">{t("Smaller files save space. Higher compression can reduce accuracy.")}</p>
        <details className="space-y-1 text-[12px] text-muted [overflow-wrap:anywhere]">
          <summary className="focus-ring cursor-pointer font-medium">{t("Technical details")}</summary>
          <p>{files.repo} · {files.revision}</p>
          <p>{files.license && files.license !== "other" ? t("License {name}", { name: files.license }) : t("Check the license on Hugging Face")}</p>
          {files.base && <p>{t("Base model reported by the publisher")} · {files.base}</p>}
          {model && <p>{t("Total parameters reported by Hugging Face")} · {model.parameters.toLocaleString(lang)} {model.architecture}</p>}
          {selected && (selected.parts ?? [selected]).map(part => <p key={part.file}>{part.file} · SHA-256 {part.sha256}</p>)}
          {extra && <p>{extra.file} · SHA-256 {extra.sha256}</p>}
        </details>
      </div>}
    </>
  );
}

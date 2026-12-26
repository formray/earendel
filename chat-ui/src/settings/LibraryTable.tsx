import { useId, useState, type ReactNode } from "react";
import { Popover } from "radix-ui";
import { ArrowDown, ArrowUp, ArrowDownCircle, Check, ChevronRight, CircleCheck, CircleX, Ellipsis, ExternalLink, HardDrive, HardDriveDownload, Info, Trash2, TriangleAlert, Unplug } from "lucide-react";
import { msg, useLang, useT } from "@/i18n/i18n";
import { cx, IconButton, Menu, menuContent, MenuItem } from "@/kit";
import { shortQuant } from "@/ui/modelLabel";
import { profileFor } from "./lightProfiles";
import { ModelSources } from "./LightAdvice";
import { catalogSpec, type Sort, type Spec } from "./comparison";
import type { RenderFiles } from "./FindModels";
import { catalogText } from "./catalogText";
import { Meter } from "./controls";
import { ModelLogo } from "./ModelLogo";
import { actionTitle, badges, contextNow, downloading, target, fits, METRICS, metric, offerState, onExternalDisk, pairing, quantization, reason, recommended, ROLES, compatible, levelName, unplugged, type LibraryModel } from "./library";
import { openLink } from "./shell";
import { memory, size } from "./units";
import type { LibraryActions } from "./useModelLibrary";

export type RowState = { selected: Record<string, string>; onDisk: Set<string>; inMemory: Set<string> };

type CompactProps = { role: string; state: RowState; actions: LibraryActions; external?: boolean; defaultExpanded?: boolean };

export function CompactLibrary({ models, ...props }: CompactProps & { models: LibraryModel[] }) {
  return (
    <ul aria-label={props.role} className="divide-y divide-line/55">
      {models.map((m) => <CompactRow key={m.id} model={m} {...props} />)}
    </ul>
  );
}

// Short task descriptions are editorial hints. Hardware, supported inputs and
// the exact format still come from the file in the catalog.
const activities: Record<string, string> = {
  "Inkling 2 Mini": msg("Documents and long chats"),
  "Qwen3.8 27B": msg("Multi-step questions"),
  "Qwen3.6 27B": msg("Analysis and drafting"),
  "Gemma 4 26B-A4B": msg("Fast responses and image reading"),
  "Gemma 4 12B": msg("Reading images and long texts"),
  "Magistral Small 2509": msg("Reasoning over text"),
  "Qwen4 35B-A3B": msg("Code and complex projects"),
  "Qwen3.6 35B-A3B MTP": msg("Code and screenshots"),
  "Qwen3.6 35B-A3B": msg("Text and code"),
  "Muse Glimmer 1.5 30B": msg("Code and tool use"),
  "Granite 4.2 30B": msg("Long documents and multi-step questions"),
  "GLM-4.7-Flash": msg("Working with long texts"),
  "Qwen3-Coder 30B-A3B": msg("Writing and debugging code"),
  "Ling-3.2-air": msg("Documents and tool use"),
  "gpt-oss-120b": msg("Reasoning and code"),
  "Flint 40B": msg("Text analysis"),
};

function CompactRow({ model, role, state, actions, external = false, defaultExpanded = false }: CompactProps & { model: LibraryModel }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(defaultExpanded);
  const id = useId();
  const offer = model.offer;
  const selected = state.selected[role] === model.id;
  const onDisk = state.onDisk.has(model.id);
  const quant = quantization(model);
  const format = quant === "Q4_K_M" ? "Q4" : shortQuant(quant);
  const suffix = [quant, format].find((q) => q && model.name.endsWith(` ${q}`));
  const name = suffix ? model.name.slice(0, -suffix.length - 1) : model.name;
  const profile = model.role === "Light" ? profileFor(name, quant) : undefined;
  const use = t(profile?.use ?? activities[name] ?? (role === "Heavy" ? "Demanding tasks" : role === "Medium" ? "Jobs and long chats" : "Everyday tasks"));
  const transfer = !offer?.publisher && downloading(offer);
  const queued = !offer?.publisher && offer?.download?.state === "queued";
  const disconnected = unplugged(model);
  const ready = offer?.installed ? !!offer.path : !!offer?.arcLevel && !offer.publisher;
  const downloadable = offer && !offer.publisher && !onDisk && !offer.installed && !offer.arcLevel && compatible(model);
  const local = <LocalCopy model={model} state={state} actions={actions} external={external} compact />;
  const command = (label: string, run: () => void) => (
    <button type="button" aria-describedby={`${id}-name`} className="focus-ring min-h-[34px] min-w-[76px] rounded-[10px] bg-panel px-3 py-1 font-medium hover:bg-line" onClick={run}>
      {label}
    </button>
  );
  // The publisher flow opens its own consent dialog and measures the file before assignment.
  // It must never enter the catalog download, cancellation or removal routes.
  let primary: ReactNode;
  if (transfer) primary = local;
  else if (queued) primary = t("Queued");
  else if (disconnected) primary = <span className="text-warn">{t("Disk not connected")}</span>;
  else if (!compatible(model)) primary = <span className="text-warn">{t("Incompatible")}</span>;
  else if (offer?.publisher && offer.publisherState !== "ready") {
    primary = offer.publisherState
      ? t(offer.publisherState === "pending" ? "Downloading…" : offer.publisherState === "error" ? "Check failed" : "Checking…")
      : command(t("Review file"), () => actions.select(model));
  } else if (selected && onDisk) {
    primary = <span className="inline-flex items-center gap-1 font-medium text-accent"><Check size={16} aria-hidden />{t("Selected")}</span>;
  } else if (offer && ready) {
    const level = levelName(target(offer));
    primary = command(level === role ? t("Use") : t("Use as {level}", { level }), () => actions.select(model));
  } else if (downloadable) primary = command(t("Download"), () => actions.download(model));
  else primary = <span className="text-muted">{t(onDisk ? "On disk" : "Unavailable")}</span>;

  return (
    <li data-model-id={model.id} data-light-file={role === "Light" ? offer?.sha256 : undefined} tabIndex={-1}
      className="text-[12.5px] focus:bg-accent-soft/50 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent">
      <div className="flex items-center gap-3">
        <button type="button" aria-label={`${t("Model details")}: ${name}${format ? ` ${format}` : ""}`} aria-describedby={`${id}-use`}
          aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}
          className="focus-ring flex min-h-[60px] min-w-0 flex-1 items-center gap-2 rounded-lg px-1 py-2 text-left hover:bg-panel">
          <ModelLogo model={model} />
          <span className="min-w-0 flex-1">
            <span id={`${id}-name`} className="flex flex-wrap items-baseline gap-x-1">
              <span className="text-[14px] font-semibold [overflow-wrap:anywhere]">{name}</span>
              {format && <span className="text-[11.5px] text-muted"> {format}</span>}
            </span>
            <span id={`${id}-use`} className="block text-muted [overflow-wrap:anywhere]">{use}</span>
          </span>
          <ChevronRight size={16} aria-hidden className={cx("shrink-0 text-muted", open && "rotate-90")} />
        </button>
        <div className="flex min-w-[76px] max-w-[45%] justify-center text-center">{primary}</div>
      </div>
      {model.note && <p role="status" className={cx("px-1 pb-2", model.note.problem ? "text-warn" : "text-ok")}>{model.note.text}</p>}
      {offer?.download?.state === "failed" && <p role="status" className="px-1 pb-2 text-warn">{offerState(offer, null, lang)}</p>}
      {open && (
        <div id={id} className="space-y-3 px-1 pb-4 leading-relaxed [overflow-wrap:anywhere]">
          <dl className="grid grid-cols-2 gap-2 rounded-lg bg-panel px-3 py-2 sm:grid-cols-4">
            {METRICS.map((x) => (
              <div key={x.id}>
                <dt className="text-[11.5px] text-muted">{t(x.title)}</dt>
                <dd className="font-medium tabular-nums">{metric(model, x.id, lang)}</dd>
              </div>
            ))}
          </dl>
          {!transfer && !queued && !disconnected && (
            <div className="flex flex-wrap items-center justify-between gap-2">
              {local}
              {downloadable && !selected && <Assignment model={model} state={state} select={actions.select} />}
            </div>
          )}
          {selected && offer?.inUse && !offer.arcLevel && levelName(offer.role) === role && (
            <button type="button" className="focus-ring rounded text-accent hover:underline" onClick={() => void actions.reset(offer.role)}>
              {t("Back to Arc’s model")}
            </button>
          )}
          {role === "Light" && recommended(offer) && fits(model) === true &&
            <p className="font-medium text-accent">{t("Recommended for this Mac|file")}</p>}
          <div><ModelDetails model={model} inline /></div>
        </div>
      )}
    </li>
  );
}

// The remaining width belongs to the name. A narrow Settings panel scrolls inside
// the table, so Q4 and Q8 files with long titles are always distinguishable.
const columns = [
  ["name", msg("Model"), 0], ["ram", "RAM", 94], ["disk", msg("Disk"), 88],
  ["context", msg("Context"), 90], ["images", msg("Images"), 92],
] as const;
const minWidth = 188 + columns.reduce((n, [, , width]) => n + width, 0);

type GroupProps = CompactProps & {
  models: LibraryModel[];
  titled: boolean;
  specs?: Spec[];
  sort?: Sort;
  onSort?: (next: Sort) => void;
  renderFiles?: RenderFiles;
  assigned?: Record<string, string>;
};

export function LibraryGroup({ role, models, titled, specs = models.map(catalogSpec), sort, onSort, ...props }: GroupProps) {
  const t = useT();
  return (
    <div className="overflow-x-auto">
      <table className="w-full table-fixed border-collapse text-center text-[12.5px] tabular-nums" style={{ minWidth }} aria-label={role || t("All levels")}>
        <thead className="bg-panel/70 text-muted">
          <tr>
            {columns.map(([key, text, width]) => {
              const active = sort?.key === key;
              const asc = (key !== "images" && key !== "context") !== !!sort?.reverse;
              return <th key={key} scope="col" style={width ? { width } : undefined} aria-sort={active ? asc ? "ascending" : "descending" : undefined}>
                <button type="button" className={cx("focus-ring flex min-h-9 w-full items-center gap-1 font-medium hover:text-ink",
                  key === "name" ? "justify-start pl-2" : "justify-center", key === "images" && "pr-4", active && "text-accent")}
                  onClick={() => onSort?.({ key, reverse: active && !sort?.reverse })}>
                  {t(text)}{active && (asc ? <ArrowUp size={13} aria-hidden /> : <ArrowDown size={13} aria-hidden />)}
                </button>
              </th>;
            })}
          </tr>
        </thead>
        {specs.map(spec => <ComparisonRow key={spec.id} spec={spec} role={role} titled={titled} {...props} />)}
      </table>
    </div>
  );
}

function ComparisonRow({ spec, role, titled, state, actions, external, renderFiles, assigned }: Omit<GroupProps, "models"> & { spec: Spec }) {
  const t = useT();
  const lang = useLang();
  const [open, setOpen] = useState(false);
  const id = useId();
  const { model, file, name, quant, ram, estimated, disk, context, images, fit } = spec;
  const level = role || model?.role;
  const current = model ? state.selected[level!] === model.id
    : Object.entries(assigned ?? {}).some(([k, path]) => (!role || levelName(k) === role) && path === file.path);
  const offer = model?.offer;
  const label = [name, quant].filter(Boolean).join(" ");
  const status = fit === false ? t("Incompatible") : model && unplugged(model) ? t("Disk not connected")
    : spec.unavailable ? t("Check failed") : current ? t("Selected") : file ? (file.added ? t("On disk") : "Hugging Face")
    : model && state.inMemory.has(model.id) ? t("In memory") : spec.suggested ? t("Recommended for this Mac|file")
    : state.onDisk.has(spec.id) ? t("On disk") : undefined;
  return (
    <tbody data-model-id={spec.id} className="border-b border-line/70">
      {/* WebKit can stretch a positioned pseudo-element on a table row over the headers. */}
      <tr className="cursor-pointer hover:bg-panel/60 focus-within:bg-panel/60"
        onClick={event => {
          if (!(event.target as Element).closest("button")) setOpen(v => !v);
        }}>
        <td className="py-2.5 text-left">
          <button type="button" aria-expanded={open} aria-controls={open ? id : undefined}
            aria-label={t("Model details") + ": " + label}
            className="focus-ring flex min-h-[48px] w-full items-center gap-2 pl-2 text-left"
            onClick={() => setOpen(!open)}>
            <ModelLogo model={{ name }} size={20} />
            <span className="min-w-0">
              <span className="block break-words text-[13.5px] font-semibold [overflow-wrap:anywhere]">{name}</span>
              <span className="mt-0.5 flex flex-wrap items-baseline gap-x-1.5 break-words text-[11.5px] text-muted">
                {quant && <span>{quant}</span>}
                {titled && model && <span>{model.role}</span>}
                {status && <span className={cx((current || spec.suggested) && "text-accent", (spec.unavailable || fit === false) && "text-warn")}>{status}</span>}
              </span>
            </span>
          </button>
        </td>
        <td>{ram ? (estimated ? "≈" : "") + memory(ram, lang) : "—"}</td>
        <td>{disk ? size(disk, lang) : "—"}</td>
        <td>{context ? Math.floor(context / 1024) + "K" : "—"}</td>
        <td><span className="flex items-center pr-1"><span className="flex flex-1 items-center justify-center gap-1 text-muted">
          {images == null ? "—" : images ? <span className="inline-flex items-center gap-1 text-accent"><Check size={13} aria-hidden />{t("Yes")}</span> : t("No")}
        </span><ChevronRight aria-hidden size={15} className={cx("text-muted", open && "rotate-90")} /></span></td>
      </tr>
      {open && <tr id={id}><td colSpan={columns.length} className="pb-3 text-left">
        <div className="space-y-2 rounded-lg bg-panel px-4 py-3 leading-relaxed [overflow-wrap:anywhere]">
          {model ? <>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Assignment model={model} state={state} select={actions.select} />
              <LocalCopy model={model} state={state} actions={actions} external={!!external} />
            </div>
            <ModelDetails model={model} inline />
            {offer?.file && <p className="text-[11.5px] text-muted">{offer.file}</p>}
            {model.note && <p role="status" className={model.note.problem ? "text-warn" : "text-ok"}>{model.note.text}</p>}
            {offer?.download?.state === "failed" && <p role="status" className="text-warn">{offerState(offer, null, lang)}</p>}
          </> : renderFiles?.([file], role || undefined)}
        </div>
      </td></tr>}
    </tbody>
  );
}

function Assignment({ model, state, select }: { model: LibraryModel; state: RowState; select: LibraryActions["select"] }) {
  const t = useT();
  const lang = useLang();
  if (state.selected[model.role] === model.id)
    return (
      <span aria-label={`${t("Assigned to")} ${model.role}`} className="inline-flex h-6 items-center gap-1 rounded-full bg-accent-soft px-2.5 text-[11.5px] font-semibold text-accent">
        <Check size={12} aria-hidden />
        {model.role}
      </span>
    );
  if (!compatible(model))
    return (
      <Explain trigger={<CompatibilityMark />} label={`${t("Compatibility")}: ${model.name}`}>
        <p className="font-semibold">{t("Model memory budget")}</p>
        <p className="mt-1 text-muted">{reason(model, lang)}</p>
      </Explain>
    );
  const offer = model.offer;
  if (!offer || downloading(offer) || unplugged(model) || offer.download?.state === "queued") return null;
  if (offer.publisher && offer.publisherState !== "ready") {
    if (offer.publisherState) return <span className="text-muted">{t(offer.publisherState === "pending" ? "Downloading…" : offer.publisherState === "error" ? "Check failed" : "Checking…")}</span>;
    return <button type="button" className="focus-ring h-6 rounded-full border border-edge px-2.5 text-[11.5px] font-medium hover:bg-panel" onClick={() => select(model)}>{t("Review file")}</button>;
  }
  return (
    <button
      type="button"
      title={actionTitle(offer, lang)}
      onClick={() => select(model)}
      className="focus-ring h-6 max-w-[124px] truncate rounded-full border border-edge px-2.5 text-[11.5px] font-medium hover:bg-panel"
    >
      {t("Use as {level}", { level: levelName(target(offer)) })}
    </button>
  );
}

function CompatibilityMark() {
  const t = useT();
  return (
    <span className="inline-flex items-center gap-1 text-[12px] text-warn">
      <TriangleAlert size={12} aria-hidden />
      {t("Incompatible")}
      <Info size={12} aria-hidden />
    </span>
  );
}

/** `external`: the external models folder is set and its disk plugged in (a download may go there). */
function LocalCopy({ model, state, actions, external, compact }: { model: LibraryModel; state: RowState; actions: LibraryActions; external: boolean; compact?: boolean }) {
  const t = useT();
  const lang = useLang();
  const offer = model.offer;
  if (offer?.publisher) {
    const { repo, revision } = offer.publisher;
    return (
      <div className="text-muted">
        <span>{t(offer.installed ? "On disk" : "Not downloaded")}</span>
        <button type="button" className="focus-ring block text-[11.5px] text-accent hover:underline" onClick={() => openLink(`https://huggingface.co/${repo}/tree/${revision}`)}>Hugging Face ↗</button>
      </div>
    );
  }
  const transfer = offer?.download;
  if (offer && transfer && downloading(offer))
    return (
      <div className="space-y-1">
        <div className="flex items-center gap-1.5">
          <Meter fraction={transfer.total > 0 ? transfer.done / Math.max(transfer.done, transfer.total) : 0} label={offerState(offer, null, lang)} width="w-24" />
          <IconButton label={t("Cancel download")} onClick={() => void actions.cancel(model)}>
            <CircleX size={14} />
          </IconButton>
        </div>
        <p className="text-[11.5px] text-muted tabular-nums">{transfer.state === "verifying" ? offerState(offer, null, lang) : `${size(transfer.done, lang)} / ${size(transfer.total, lang)}`}</p>
      </div>
    );
  const onDisk = state.onDisk.has(model.id);
  return (
    <div className="flex items-center gap-1">
      {state.inMemory.has(model.id) ? (
        <span className="inline-flex items-center gap-1.5">
          <span className="h-1.5 w-1.5 rounded-full bg-ok" aria-hidden />
          {t("In memory")}
        </span>
      ) : onDisk ? (
        <span className="inline-flex items-center gap-1 whitespace-nowrap text-muted">
          <HardDrive size={12} aria-hidden />
          {t(onExternalDisk(model) ? "On external disk" : "On disk")}
        </span>
      ) : unplugged(model) ? (
        <span className="inline-flex items-center gap-1 text-warn">
          <Unplug size={12} aria-hidden />
          {t("Disk not connected")}
        </span>
      ) : (
        <span className="text-muted">{t("Not downloaded")}</span>
      )}
      <span className="ml-auto flex items-center">
        {offer && onDisk && !offer.borrowed && !offer.arcLevel && offer.path && offer.location !== "external" && (
          <IconButton label={t(offer.disk === "external" ? "Remove from the external disk" : "Remove from the Mac")} onClick={() => actions.remove(model)}>
            <Trash2 size={14} />
          </IconButton>
        )}
        {offer && onDisk && offer.installed && offer.path && (!compact || compatible(model)) && (
          <Menu
            align="end"
            label={t("Use for another level…")}
            trigger={
              <IconButton label={t("Use for another level…")}>
                <Ellipsis size={14} />
              </IconButton>
            }
          >
            {ROLES.map((r) => (
              <MenuItem key={r} disabled={state.selected[levelName(r)] === model.id} onSelect={() => actions.assign(model, r)}>
                {t("Use as Arc {level}", { level: levelName(r) })}
              </MenuItem>
            ))}
          </Menu>
        )}
        {!compact && offer && !onDisk && !offer.disconnected && compatible(model) && (
          <IconButton label={t("Download")} onClick={() => actions.download(model)}>
            <ArrowDownCircle size={14} />
          </IconButton>
        )}
        {offer && !onDisk && !offer.disconnected && compatible(model) && external && (
          <IconButton label={t("Download to external disk")} onClick={() => actions.download(model, true)}>
            <HardDriveDownload size={14} />
          </IconButton>
        )}
      </span>
    </div>
  );
}

/** The model's details: what it is, whether it fits, the pairing, its facts, the rankings link. */
function ModelDetails({ model, inline }: { model: LibraryModel; inline?: boolean }) {
  const t = useT();
  const lang = useLang();
  const offer = model.offer;
  const about = offer ? catalogText(offer.about, lang) : "";
  const pair = pairing(model, lang);
  const fit = fits(model);
  const facts = offer ? badges(offer, lang).filter((b) => b.tone === "plain" && b.text !== offer.license) : [];
  return (
    <>
      {!inline && <p className="flex items-center gap-2 text-[14px] font-semibold"><ModelLogo model={model} />{model.name}</p>}
      {about && (!inline || !/^I?Q\d\w*( · MTP)?$/.test(about)) && <p className="mt-1">{about}</p>}
      <div className="my-2 h-px bg-line/60" />
      {fit !== undefined && (
        <p className={cx("flex items-center gap-1.5", fit ? "text-accent" : "text-warn")}>
          {fit ? <CircleCheck size={13} aria-hidden /> : <TriangleAlert size={13} aria-hidden />}
          {fit ? t("Fits on your Mac") : reason(model, lang)}
        </p>
      )}
      {pair && pair !== about && <p className="mt-1">{pair}</p>}
      {fit && model.choice && <Fact name={t("Most on this Mac")} value={metric(model, "context", lang)} />}
      {fit && contextNow(model, lang) && <Fact name={t("Now")} value={contextNow(model, lang)!} />}
      {facts.length > 0 && <p className="mt-1 text-muted">{facts.map((b) => b.text).join(" · ")}</p>}
      {offer?.params && <Fact name={t("Parameters")} value={catalogText(offer.params, lang)} />}
      {offer?.license && <Fact name={t("License")} value={offer.license} />}
      {model.choice?.isDefault && <p className="mt-1 font-semibold">{t("Default")}</p>}
      {model.role === "Light" && <div className="mt-2 border-t border-line pt-2">
        <ModelSources name={catalogSpec(model).name} quant={quantization(model)} />
      </div>}
      <button type="button" onClick={() => openLink("https://artificialanalysis.ai/models")} className="focus-ring mt-2 inline-flex items-center gap-1 rounded text-accent hover:underline">
        <ExternalLink size={12} aria-hidden />
        {t("External benchmarks · Artificial Analysis")}
      </button>
      {!inline && model.note && <p className="mt-1 text-warn">{model.note.text}</p>}
    </>
  );
}

const Fact = ({ name, value }: { name: string; value: string }) => (
  <p className="mt-1 flex justify-between gap-3">
    <span className="text-muted">{name}</span>
    <span>{value}</span>
  </p>
);

/** A small button that opens an explanation beside it. */
function Explain({ trigger, label, icon, children }: { trigger: ReactNode; label: string; icon?: boolean; children: ReactNode }) {
  return (
    <Popover.Root>
      <Popover.Trigger aria-label={label} className={cx("focus-ring shrink-0 rounded", icon && "p-1 text-muted hover:text-ink")}>
        {trigger}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content side="bottom" align="start" sideOffset={4} collisionPadding={8} className={cx(menuContent, "max-h-[var(--radix-popover-content-available-height)] w-[300px] max-w-[calc(100vw-16px)] overflow-y-auto p-4 text-[12.5px] leading-relaxed")}>
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

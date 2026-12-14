import type { ReactNode } from "react";
import { Popover } from "radix-ui";
import { ArrowDownCircle, Check, CircleCheck, CircleX, Cpu, Ellipsis, ExternalLink, HardDrive, HardDriveDownload, Info, Layers, Trash2, TriangleAlert, Unplug, Zap } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { cx, IconButton, Menu, menuContent, MenuItem } from "@/kit";
import { catalogText } from "./catalogText";
import { Meter } from "./controls";
import { actionTitle, badges, contextNow, contextNowIfLess, downloading, target, fits, METRICS, metric, offerState, onExternalDisk, pairing, reason, ROLES, compatible, levelName, unplugged, type LibraryModel } from "./library";
import { openLink } from "./shell";
import { size } from "./units";
import type { LibraryActions } from "./useModelLibrary";

// The models of one level as a table (LocalModelLibrary.swift `group`): name with its details, which level
// uses it or «Use as», RAM, disk, context, quantisation, and the local copy with its one action.

const ICON: Record<string, typeof Zap> = { Light: Zap, Medium: Layers, Heavy: Cpu };

export type RowState = { selected: Record<string, string>; onDisk: Set<string>; inMemory: Set<string> };

// Column widths (px). The model's column takes the rest, never under MODEL_MIN: below that the table scrolls sideways
// (rc.20, 2026-12-11: at 1024 px the names were cut and «does not fit now» took three lines; at 800 px the model's
// column was gone). The sum fits the widest Settings window, so there it never scrolls: the table's box measured 718 px
// there (rc.20 gate, 1440 px), not the page's 736. A long name wraps in its column instead of being cut.
const COLUMN = { role: 132, metric: 62, context: 84, local: 172 };
const MODEL_MIN = 144;
const MIN_WIDTH = MODEL_MIN + COLUMN.role + COLUMN.local + METRICS.reduce((sum, m) => sum + (m.id === "context" ? COLUMN.context : COLUMN.metric), 0);

export function LibraryGroup({ role, models, titled, state, actions, external = false }: { role: string; models: LibraryModel[]; titled: boolean; state: RowState; actions: LibraryActions; external?: boolean }) {
  const t = useT();
  const lang = useLang();
  const Icon = ICON[role] ?? Cpu;
  return (
    <section aria-label={role}>
      {titled && (
        <h3 className="mb-2 flex items-center gap-1.5 px-1 text-[13px] font-semibold">
          <Icon size={13} className="text-muted" aria-hidden />
          {role}
          <span className="font-normal text-muted tabular-nums">{models.length}</span>
        </h3>
      )}
      <div className="overflow-x-auto rounded-xl border border-line">
      <table className="w-full table-fixed bg-raised text-[12.5px]" style={{ minWidth: MIN_WIDTH }}>
        <thead className="bg-panel/60 text-left text-[12px] text-muted">
          <tr>
            <th className="px-3.5 py-2 font-semibold">{t("Model")}</th>
            <th className="py-2 font-semibold" style={{ width: COLUMN.role }}>
              {t("Role")}
            </th>
            {METRICS.map((m) => (
              <th key={m.id} className="py-2 font-semibold" style={{ width: m.id === "context" ? COLUMN.context : COLUMN.metric }}>
                {t(m.title)}
              </th>
            ))}
            <th className="py-2 pr-3.5 font-semibold" style={{ width: COLUMN.local }}>
              {t("Local copy")}
            </th>
          </tr>
        </thead>
        <tbody>
          {models.map((m) => (
            <tr key={m.id} className="border-t border-line align-top">
              <td className="px-3.5 py-2.5">
                <div className="flex min-w-0 items-center gap-1">
                  <span className="min-w-0 break-words font-semibold" title={m.name}>
                    {m.name}
                  </span>
                  <ModelInfo model={m} />
                </div>
                {m.note && <p className={cx("mt-1 text-[12px]", m.note.problem ? "text-warn" : "text-ok")}>{m.note.text}</p>}
                {m.offer?.download?.state === "failed" && <p className="mt-1 text-[12px] text-warn">{offerState(m.offer, null, lang)}</p>}
              </td>
              <td className="py-2.5">
                <Assignment model={m} state={state} select={actions.select} />
              </td>
              {METRICS.map((x) => (
                <td key={x.id} className="py-2.5 tabular-nums">
                  {metric(m, x.id, lang)}
                  {x.id === "context" && contextNowIfLess(m, lang) && (
                    <span className="block pr-1 text-[11px] leading-tight text-muted" title={t("If you choose it now")}>
                      {contextNowIfLess(m, lang)}
                    </span>
                  )}
                </td>
              ))}
              <td className="py-2.5 pr-3.5">
                <LocalCopy model={m} state={state} actions={actions} external={external} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      </div>
    </section>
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
  if (!offer || downloading(offer)) return null;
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
function LocalCopy({ model, state, actions, external }: { model: LibraryModel; state: RowState; actions: LibraryActions; external: boolean }) {
  const t = useT();
  const lang = useLang();
  const offer = model.offer;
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
        {offer && onDisk && !offer.arcLevel && offer.path && offer.location !== "external" && (
          <IconButton label={t(offer.disk === "external" ? "Remove from the external disk" : "Remove from the Mac")} onClick={() => actions.remove(model)}>
            <Trash2 size={14} />
          </IconButton>
        )}
        {offer && onDisk && offer.installed && offer.path && (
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
        {offer && !onDisk && !offer.disconnected && compatible(model) && (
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
function ModelInfo({ model }: { model: LibraryModel }) {
  const t = useT();
  const lang = useLang();
  const offer = model.offer;
  const about = offer ? catalogText(offer.about, lang) : "";
  const pair = pairing(model, lang);
  const fit = fits(model);
  const facts = offer ? badges(offer, lang).filter((b) => b.tone === "plain" && b.text !== offer.license) : [];
  return (
    <Explain trigger={<Info size={13} aria-hidden />} label={`${t("Model details")}: ${model.name}`} icon>
      <p className="text-[14px] font-semibold">{model.name}</p>
      {about && <p className="mt-1">{about}</p>}
      <div className="my-2 h-px bg-line" />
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
      <button type="button" onClick={() => openLink("https://artificialanalysis.ai/models")} className="focus-ring mt-2 inline-flex items-center gap-1 rounded text-accent hover:underline">
        <ExternalLink size={12} aria-hidden />
        {t("Artificial Analysis model rankings")}
      </button>
      {model.note && <p className="mt-1 text-warn">{model.note.text}</p>}
    </Explain>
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
        <Popover.Content side="bottom" align="start" sideOffset={4} className={cx(menuContent, "w-[300px] p-4 text-[12.5px] leading-relaxed")}>
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

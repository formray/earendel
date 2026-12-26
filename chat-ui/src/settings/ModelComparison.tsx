import { useState } from "react";
import { Check, ChevronDown, ChevronRight, Info, Search, SlidersHorizontal } from "lucide-react";
import { msg, useLang, useT } from "@/i18n/i18n";
import { Button, cx, Menu, MenuItem } from "@/kit";
import { catalogSpec, localSpec, sortSpecs, type Sort } from "./comparison";
import { FILTERS, filterLibrary, levelName, ROLES, type Filter, type LibraryModel } from "./library";
import { LibraryGroup, type RowState } from "./LibraryTable";
import type { Mine } from "./modelSearch";
import type { RenderFiles } from "./FindModels";
import type { Machine } from "./machine";
import type { LibraryActions } from "./useModelLibrary";
import { macosGB, memory, size } from "./units";

const sorts = {
  recommended: [msg("Recommended|sort")],
  ram: [msg("Least RAM"), msg("Most RAM")],
  disk: [msg("Least disk space"), msg("Most disk space")],
  context: [msg("Longest context"), msg("Shortest context")],
  images: [msg("Images first"), msg("Text only first")],
  name: [msg("Model name"), msg("Name Z–A")],
};
const keys = Object.keys(sorts) as Sort["key"][];

type Props = {
  level?: string;
  quick: boolean;
  models: LibraryModel[];
  picks: LibraryModel[];
  files: Mine[];
  renderFiles: RenderFiles;
  initialQuery: string;
  initialFilter: Filter;
  state: RowState;
  machine: Machine | null;
  actions: LibraryActions;
  external: boolean;
  loadedPaths: Set<string>;
  hubDownloading: boolean;
};

export function ModelComparison({ level, quick, models, picks, files, renderFiles, initialQuery, initialFilter, state, machine, actions, external, loadedPaths, hubDownloading }: Props) {
  const t = useT();
  const lang = useLang();
  const [sort, setSort] = useState<Sort>({ key: "ram" });
  const [scope, setScope] = useState(level);
  const [short, setShort] = useState(quick && !!picks.length);
  const [query, setQuery] = useState(initialQuery);
  const [filter, setFilter] = useState(initialFilter);
  const picking = short && !!picks.length;
  const catalog = models.filter(m => !scope || m.role === scope);
  const locals = files.map(f => localSpec(f, scope)).filter(s => !scope || s.fit);
  const total = catalog.length + locals.length;
  const visible = picking ? picks : filterLibrary(catalog, { query, filter, onDisk: state.onDisk });
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const own = picking ? [] : locals.filter(s => filter !== "downloads" &&
    (filter !== "excluded" || s.fit === false) &&
    words.every(w => [s.name, s.file?.file, s.file?.repo, s.quant].some(v => v?.toLocaleLowerCase().includes(w))));
  const rows = [...visible.map(catalogSpec), ...own];
  const sorted = sortSpecs(rows, sort, lang);
  const fits = rows.filter(r => r.fit === true);
  const available = fits.filter(r => !r.unavailable);
  const low = sortSpecs(available.filter(r => r.ram), { key: "ram" }, lang)[0];
  const pictures = available.filter(x => x.images);
  const chip = machine?.chip?.replace(/^Apple /, "");
  const hardware = [chip, machine?.memoryGB ? Math.round(macosGB(machine.memoryGB)) + " GB RAM" : ""].filter(Boolean).join(", ");
  const tab = (label: string, active: boolean, click: () => void) => (
    <button key={label} type="button" aria-pressed={active} onClick={click}
      className={cx("focus-ring rounded-md px-2.5 py-1 text-[12.5px] font-medium", active ? "bg-accent-soft text-accent" : "text-muted hover:bg-panel")}>
      {label}
    </button>
  );
  const sortText = t(sorts[sort.key][sort.reverse ? 1 : 0]!);
  return (
    <div className="space-y-4" data-setting="modelLibrary">
      <div className="flex flex-wrap items-center gap-2">
        <div className="mr-auto flex flex-wrap gap-1">
          {level ? <>
            {picks.length > 0 && tab(t("Quick picks") + " · " + picks.length, picking, () => setShort(true))}
            {tab(t("{level} library", { level }) + " · " + total, !picking, () => setShort(false))}
          </> : [undefined, ...ROLES.map(levelName)].map(l => tab(l ?? t("All levels"), l === scope, () => setScope(l)))}
        </div>
        {!picking && <>
          <Menu label={t("Filter models")} align="end" trigger={
            <Button size="sm" aria-label={t("Filter models")} variant={filter === "all" ? "quiet" : "plain"}>
              <SlidersHorizontal size={14} aria-hidden />
              {filter !== "all" && t(FILTERS.find(x => x.id === filter)!.label)}
            </Button>
          }>
            {FILTERS.map(f => <MenuItem key={f.id} onSelect={() => setFilter(f.id)}>
              <Check size={13} className={filter === f.id ? "" : "invisible"} aria-hidden />{t(f.label)}
            </MenuItem>)}
          </Menu>
          <label className="flex h-7 w-40 items-center gap-1.5 rounded-control border border-edge bg-raised px-2 text-[12.5px] focus-within:ring-1 focus-within:ring-accent">
            <Search size={14} className="shrink-0 text-muted" aria-hidden />
            <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={e => setQuery(e.target.value)}
              placeholder={t("Find a model")} aria-label={t("Find a model")} className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint" />
          </label>
        </>}
        <Menu label={t("Sort")} align="end" trigger={
          <Button size="sm" variant="quiet" aria-label={t("Sort") + ": " + sortText}>
            {sortText}<ChevronDown size={14} aria-hidden />
          </Button>
        }>
          {keys.map(key => <MenuItem key={key} onSelect={() => setSort({ key })}>
            <Check size={13} className={sort.key === key && !sort.reverse ? "" : "invisible"} aria-hidden />{t(sorts[key][0]!)}
          </MenuItem>)}
        </Menu>
      </div>
      {!level && <p className="text-[12.5px] text-muted">
        {t("{n} models · {d} on disk · {m} in memory", { n: total,
          d: catalog.filter(m => state.onDisk.has(m.id)).length + locals.length,
          m: catalog.filter(m => state.inMemory.has(m.id)).length + locals.filter(x => loadedPaths.has(x.id)).length })}
      </p>}
      {rows.length ? <>
        <div className="flex flex-wrap items-center gap-1.5 pl-1 text-[12.5px] text-muted">
          {fits.length === rows.length && <Check size={15} aria-hidden className="text-ok" />}
          <span>{fits.length === rows.length
            ? rows.length === 1 ? t("Fits on your Mac") : t("All {n} versions fit on this Mac", { n: rows.length })
            : t("{n} of {total} versions confirmed to fit on this Mac", { n: fits.length, total: rows.length })}
            {hardware && " · " + hardware}</span>
        </div>
        {sort.key === "recommended" && <p className="text-[12px] text-muted">
          {t("Compatible models first, then catalog recommendations and priority. Lower RAM breaks ties.")}
        </p>}
        <LibraryGroup role={scope ?? ""} models={visible} specs={sorted} sort={sort} onSort={setSort}
          titled={!scope} state={state} actions={actions} external={external} assigned={machine?.changed} renderFiles={renderFiles} />
        {picking && (low || pictures.length === 1) && (
          <div className="flex items-start gap-2.5 rounded-xl bg-panel px-3.5 py-3 text-[12.5px] leading-relaxed text-muted">
            <Info size={16} aria-hidden className="mt-0.5 shrink-0 text-accent" />
            <div className="space-y-1">
              {pictures.length === 1 && <p><strong className="font-semibold text-ink">{t("Need to read screenshots?")}</strong>{" "}
                {t("{model} supports images.", { model: pictures[0]!.name })}</p>}
              {low?.ram && <p><strong className="font-semibold text-ink">{t("Short on memory?")}</strong>{" "}
                {low.disk ? t("{model} needs about {ram} of RAM and {disk} of disk space.", { model: low.name, ram: memory(low.ram, lang), disk: size(low.disk, lang) })
                  : t("{model} needs about {ram} of RAM.", { model: low.name, ram: memory(low.ram, lang) })}</p>}
            </div>
          </div>
        )}
        {rows.some(r => r.estimated && r.ram) && <p className="text-[12px] text-muted">{t("≈ Estimated RAM at the listed context. Actual context depends on available memory.")}</p>}
        <details className="group text-[12px] leading-relaxed text-muted">
          <summary className="focus-ring flex w-fit cursor-pointer list-none items-center gap-1 rounded font-medium text-accent [&::-webkit-details-marker]:hidden">
            <ChevronRight className="group-open:rotate-90" size={13} aria-hidden />{t("What do the specifications mean?")}
          </summary>
          <p className="mt-2">{t("RAM is the memory a model uses while running. Disk is the space its files take up. Context is how much text it can work with at once.")}</p>
          <p className="mt-1">{t("Images tells you whether this version can read pictures. Q4 usually takes less space than Q8. A dash means information is unavailable.")}</p>
        </details>
      </> : filter === "downloads" && !query.trim() && hubDownloading ? null : <p className="py-5 text-[13px] text-muted">{t(filter === "downloads" && !query ? "No downloads in progress" : "No matching models")}</p>}
    </div>
  );
}

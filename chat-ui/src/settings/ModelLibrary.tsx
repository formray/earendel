import { useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowDownCircle, ArrowUpDown, Check, ChevronLeft, ChevronRight, Laptop, Library, Search, SlidersHorizontal, Sparkles, Table2 } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, cx, Menu, MenuItem, Notice } from "@/kit";
import { HostMissing } from "./controls";
import { LevelCards } from "./LevelCards";
import { ModelComparison } from "./ModelComparison";
import { ModelGuide } from "./ModelGuide";
import { CompactLibrary, type RowState } from "./LibraryTable";
import { FindModels, type RenderFiles } from "./FindModels";
import type { FileActions } from "./RepoFilesPane";
import { fitsRoles, type Mine } from "./modelSearch";
import { levelName, compatible, unplugged, downloading, FILTERS, filterLibrary, installed, loaded, offerState, ORDERS, selected, sortLibrary, type Filter, type LibraryModel, type Offer, type Order } from "./library";
import { machineWarning } from "./machine";
import { ThisMac } from "./ThisMac";
import { ExternalFolder } from "./ExternalFolder";
import { size } from "./units";
import { useModelLibrary } from "./useModelLibrary";

// The same host controller handles every screen. Navigation never selects or downloads a file.
const LEVELS = ["Light", "Medium", "Heavy"];
type Screen = "home" | "level" | "guide" | "details" | "library" | "mac" | "compare";
type Place = { screen: Screen; level?: string; modelId?: string; from?: Place };
const home: Place = { screen: "home" };
const navLink = "focus-ring inline-flex min-h-8 items-center gap-1.5 rounded px-1 text-[13px] font-medium text-accent hover:underline";

function destinationFor(item: string): Place {
  if (item === "modelGuide") return { screen: "guide" };
  if (item === "modelLibrary") return { screen: "library" };
  return ["externalModels", "defaultReasoning", "addModelFile"].includes(item) ? { screen: "mac" } : home;
}

type Props = { afterLevels?: ReactNode; discover?: boolean; targetItem?: string | null; visit?: object };
export function ModelLibrary({ afterLevels, discover, targetItem, visit }: Props = {}) {
  const t = useT();
  const lib = useModelLibrary();
  const [place, go] = useState<Place>(() => destinationFor(targetItem ?? ""));
  // Clicking the sidebar a second time returns to the level list. Clearing
  // a temporary search highlight must not change the page under the user.
  const [previous, remember] = useState({ visit, targetItem });
  if (previous.visit !== visit || previous.targetItem !== targetItem) {
    remember({ visit, targetItem });
    if (targetItem || previous.visit !== visit) go(destinationFor(targetItem ?? ""));
  }
  if (lib.missing) return <HostMissing what={t("The model library")} />;
  return (
    <div className="space-y-4">
      <FindModels discover={discover} showFiles={place.screen === "mac"} catalog={discover ? lib.models : undefined} machine={lib.machine} onChanged={lib.reload}>
        {(actions, files, renderFiles) => <LocalModels renderFiles={renderFiles} place={place} go={go} lib={lib} afterLevels={afterLevels} downloads={actions} files={files} />}
      </FindModels>
      {lib.ask && <ConfirmDialog title={lib.ask.title} text={lib.ask.text} action={lib.ask.action} danger={lib.ask.danger} onConfirm={lib.ask.then} onClose={lib.closeAsk} />}
    </div>
  );
}

// Keep a mix of everyday, structured data, dialogue and low-memory options.
// Only the shortlist de-duplicates editions. Installed files keep their priority.
const lightPicks = [
  "gemma-4-E4B-it-Q8_0.gguf", "NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf",
  "Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf", "LFM2.5-2.6B-Q4_K_M.gguf",
];
function shortlist(sorted: LibraryModel[], state: RowState, level: string) {
  function priority(m: LibraryModel) {
    if (m.id === state.selected[level]) return -3;
    if (downloading(m.offer) || m.offer?.publisherState === "pending") return -2;
    if (state.onDisk.has(m.id)) return -1;
    const index = lightPicks.indexOf(m.id);
    return level === "Light" && index >= 0 ? index : lightPicks.length;
  }
  const eligible = sorted.filter(m => m.id === state.selected[level] ||
    (compatible(m) && !unplugged(m) && (m.offer || state.onDisk.has(m.id))));
  const seen = new Set<string>();
  return eligible.sort((a, b) => priority(a) - priority(b)).filter(m => {
    const name = m.name.replace(/\s+I?Q\d\w*$/i, "").replace(/ MTP$/i, "");
    if (seen.has(name)) return false;
    seen.add(name);
    return true;
  }).slice(0, 4);
}

type LocalProps = Props & { place: Place; go: (p: Place) => void; downloads: FileActions; files: Mine[]; renderFiles: RenderFiles; lib: ReturnType<typeof useModelLibrary> };
function LocalModels({ lib, afterLevels, downloads, files, renderFiles, place, go }: LocalProps) {
  const t = useT();
  const lang = useLang();
  const { screen, level } = place;
  const heading = useRef<HTMLHeadingElement>(null);
  const last = useRef(place);
  useEffect(() => {
    if (last.current === place) return;
    last.current = place;
    heading.current?.closest("section.overflow-y-auto")?.scrollTo?.({ top: 0 });
    heading.current?.focus({ preventScroll: true });
  }, [place]);

  const [role, setRole] = useState<string>();
  const [filter, setFilter] = useState<Filter>("all");
  const [order, setOrder] = useState<Order>("recommended");
  const [query, setQuery] = useState("");
  const library = (scope?: string, tab: Filter = "all") => {
    setRole(scope);
    setFilter(tab);
    setQuery("");
    if (screen !== "library") go(place.from?.screen === "library" ? place.from : { screen: "library", from: place });
  };
  const [review, setReview] = useState<Offer>();
  // The host lists Hugging Face files separately. Match only the exact published
  // file; assignment waits for the Mac's inspection, even after a successful download.
  const models = lib.models.map((m): LibraryModel => {
    const o = m.offer;
    if (!o?.publisher) return m;
    const copies = files.filter(f => f.repo === o.repo && f.file === o.file);
    const local = copies.find(f => f.sha256 === o.publisher?.sha256 && f.size === o.size) ?? copies[0];
    if (local && (local.sha256 !== o.publisher.sha256 || local.size !== o.size)) {
      return { ...m, offer: { ...o, publisherState: "error" } };
    }
    const pending = downloads.started[`${o.repo}/${o.file}`];
    // Inspection checks the GPU allocation. Keep the catalog's additional
    // unified-memory allowance even if the GPU portion alone would fit.
    const fits = o.fits === false ? false : local?.measure?.fits[o.role] ?? o.fits;
    const publisherState = local
      ? local.error ? "error" : local.measure ? "ready" : "checking"
      : pending ? "pending" : undefined;
    return {
      ...m,
      note: downloads.issues?.[`${o.repo}/${o.file}`] ? { problem: true, text: downloads.issues[`${o.repo}/${o.file}`]! } : m.note,
      offer: {
        ...o, fits, publisherState, installed: !!local, path: local?.path, mmprojPath: local?.mmprojPath,
        inUse: !!local && lib.machine?.changed?.[o.role] === local.path,
      },
    };
  });
  const state: RowState = { selected: selected(models, lib.levels, lib.machine), onDisk: installed(models), inMemory: loaded(models, lib.levels) };
  const shown = sortLibrary(filterLibrary(models, { role, query, filter, onDisk: state.onDisk }), order, lang);
  // Files outside the catalog have no fixed level. Only show them in a specific level
  // when the Mac measured a fit. A matching model name alone never identifies the file.
  const outside = files.filter(f => !models.some(m => m.offer?.path === f.path ||
    (m.offer?.publisher && m.offer.repo === f.repo && m.offer.file === f.file)));
  const extras = outside.filter(f => !role || fitsRoles(f.measure).some(r => levelName(r) === role));
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const own = extras.filter(f => filter !== "downloads" &&
    (filter !== "excluded" || (f.measure && !fitsRoles(f.measure).length)) &&
    words.every(w => [f.file, f.repo].some(s => s?.toLocaleLowerCase().includes(w))));
  const cost = (f: Mine) => (order === "ram" ? f.measure?.gb : order === "size" ? f.size : 0) ?? Infinity;
  own.sort((a, b) => cost(a) - cost(b) || a.file.localeCompare(b.file, lang, { numeric: true, sensitivity: "base" }));
  const hubDownloading = filter === "downloads" && !query.trim() && Object.keys(downloads.progress ?? {}).length > 0;
  const transfers = lib.models.filter((m) => downloading(m.offer));
  const actions = { ...lib.actions, select: (m: typeof models[number]) => {
    if (!m.offer?.publisher || m.offer.publisherState === "ready") lib.actions.select(m);
    else if (!m.offer.publisherState) setReview(m.offer);
  } };
  const shared = { state, actions, external: !lib.previewPrivate && !!lib.external?.connected };
  const warning = lib.machine && machineWarning(lib.machine, lang);
  const choices = level && (screen === "level" || screen === "compare")
    ? shortlist(sortLibrary(models.filter(m => m.role === level || m.id === state.selected[level]), "recommended", lang), state, level)
    : [];
  const detail = screen === "details" && models.find(m => m.id === place.modelId);
  const compare = () => go({ screen: "compare", level: screen === "level" ? level : role, from: place });
  const titles = {
    home: t("Models on this Mac"), level: t("Choose for {level}", { level: level ?? "" }),
    guide: t("What do you want to do?"), details: t("Model details"), mac: t("This Mac"),
    library: role ? `${t("Library")} · ${role}` : t("Model library"),
    compare: level ? t("Compare {level} models", { level }) : t("Compare models"),
  };
  return (
    <>
      <div className="flex flex-wrap items-center gap-2.5">
        {screen !== "home" && (
          <button type="button" className="focus-ring grid size-8 shrink-0 place-items-center rounded-full bg-panel hover:bg-line" aria-label={t("Back")} onClick={() => go(place.from ?? home)}>
            <ChevronLeft size={17} aria-hidden />
          </button>
        )}
        <h1 ref={heading} tabIndex={-1} className="mr-auto text-[20px] font-semibold tracking-tight outline-none">{titles[screen]}</h1>
        {screen === "home" && <Button onClick={() => library()}><Library size={15} aria-hidden />{t("Library")}</Button>}
        {screen === "library" && <Button size="sm" onClick={compare}><Table2 size={14} aria-hidden />{t("Compare models")}</Button>}
      </div>
      {lib.error && <Notice tone="warn">{lib.error}</Notice>}
      {warning && screen !== "mac" && <Notice tone="warn">{warning}</Notice>}
      {screen === "home" && (
        <>
          <div data-setting="localModels">
            <LevelCards levels={lib.levels} models={models} selected={state.selected} machine={lib.machine} onActive={(name) => go({ screen: "level", level: name })} actions={lib.actions} />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <button type="button" className={navLink} onClick={() => go({ screen: "guide" })}><Sparkles size={16} aria-hidden />{t("Help me choose")}</button>
            <button type="button" className={cx(navLink, "text-muted")} onClick={() => go({ screen: "mac" })}><Laptop size={16} aria-hidden />{t("This Mac")}<ChevronRight size={14} aria-hidden /></button>
          </div>
        </>
      )}
      {screen === "level" && level && (
        <>
          {choices.length > 0 ? <CompactLibrary role={level} models={choices} {...shared} />
            : !lib.loading && !lib.error && <p className="text-[13px] text-muted">{t("No compatible models for this level.")}</p>}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <button type="button" className={navLink} onClick={() => library(level)}>{t("{level} library", { level })}<ChevronRight size={14} aria-hidden /></button>
            <button type="button" className={cx(navLink, "text-muted")} onClick={compare}><Table2 size={15} aria-hidden />{t("Compare models")}</button>
          </div>
        </>
      )}
      {(screen === "guide" || screen === "details") &&
        <div data-setting="modelGuide" hidden={screen !== "guide"}>
          <ModelGuide models={models} state={state} actions={actions} onDetails={m => go({ screen: "details", modelId: m.id, from: place })} />
        </div>}
      {screen === "details" && (detail ? <CompactLibrary role={detail.role} models={[detail]} defaultExpanded {...shared} /> : <Notice tone="warn">{t("Unavailable")}</Notice>)}
      {screen === "compare" && !lib.error && (
        <ModelComparison level={level} quick={place.from?.screen === "level"} models={models} picks={choices}
          files={outside} renderFiles={renderFiles} hubDownloading={Object.keys(downloads.progress ?? {}).length > 0}
          initialQuery={place.from?.screen === "library" ? query : ""} initialFilter={place.from?.screen === "library" ? filter : "all"}
          machine={lib.machine} loadedPaths={new Set(lib.levels.flatMap(l => l.state === "loaded" && l.path ? [l.path] : []))}
          {...shared} />
      )}
      {screen === "mac" && (
        <>
          <ThisMac machine={lib.machine} levels={lib.levels} reload={lib.reload} />
          {afterLevels}
          {lib.previewPrivate ? <p data-setting="externalModels" className="text-[12.5px] text-muted">{t("The preview saves downloads separately on this Mac. Shared files are read-only.")}</p> : lib.external && <ExternalFolder external={lib.external} onChange={(p) => void lib.actions.setExternal(p)} />}
        </>
      )}
      {review?.publisher && (
        <ConfirmDialog title={t("Download {name}?", { name: review.name })}
          text={`${size(review.size, lang)} · ${review.publisher.repo} · ${review.license}. ${t("Earendel checks the file and measures memory before you choose a level.")}`}
          action={t("Download")} onClose={() => setReview(undefined)}
          onConfirm={() => {
            const { repo, revision, sha256 } = review.publisher!;
            downloads.onDownload({ repo, revision, files: [{ file: review.file, size: review.size, sha256 }], projectors: [] }, review.file);
            setReview(undefined);
          }} />
      )}
      {lib.say && <p className={cx("text-[12.5px]", lib.say.problem ? "text-warn" : "text-ok")}>{lib.say.text}</p>}
      {transfers.length > 0 && (screen !== "library" || filter !== "downloads") && (
        <button
          type="button"
          onClick={() => library(undefined, "downloads")}
          className="focus-ring flex w-full items-center gap-3 rounded-lg bg-accent-soft/50 p-2.5 text-left text-[12.5px]"
        >
          <ArrowDownCircle size={15} className="shrink-0 text-accent" aria-hidden />
          <span className="min-w-0 flex-1">
            {transfers.map((m) => (
              <span key={m.id} className="block">
                {m.name} · {offerState(m.offer!, lib.machine, lang)}
                <span className="block text-[11.5px] text-muted tabular-nums">
                  {size(m.offer!.download!.done, lang)} / {size(m.offer!.download!.total, lang)}
                </span>
              </span>
            ))}
          </span>
          <ChevronRight size={14} className="text-muted" aria-hidden />
        </button>
      )}
      {screen === "library" && (
        <div data-setting="modelLibrary" className="space-y-4">
          <div className="flex flex-wrap items-center gap-2">
            <div className="mr-auto flex flex-wrap gap-1">
              {[undefined, ...LEVELS].map((r) => (
                <button type="button" key={r ?? "all"} aria-pressed={r === role} onClick={() => setRole(r)}
                  className={cx("focus-ring rounded-md px-2.5 py-1 text-[12.5px] font-medium", r === role ? "bg-accent-soft text-accent" : "text-muted hover:bg-panel")}>
                  {r ?? t("All levels")}
                </button>
              ))}
            </div>
            <Menu align="end" label={t("Filter models")} trigger={
              <Button size="sm" aria-label={t("Filter models")} variant={filter === "all" ? "quiet" : "plain"}>
                <SlidersHorizontal size={15} aria-hidden />
                {filter !== "all" && t(FILTERS.find(f => f.id === filter)!.label)}
              </Button>
            }>
              {FILTERS.map(f => <MenuItem key={f.id} onSelect={() => setFilter(f.id)}>
                <Check size={13} className={f.id === filter ? "" : "invisible"} aria-hidden />{t(f.label)}
              </MenuItem>)}
            </Menu>
            <Menu
              align="end"
              label={t("Sort")}
              trigger={
                <Button size="sm" variant={order !== "recommended" ? "plain" : "quiet"} aria-label={`${t("Sort")}: ${t(ORDERS.find((o) => o.id === order)!.label)}`}>
                  <ArrowUpDown size={13} aria-hidden />
                  {order !== "recommended" && t(ORDERS.find(o => o.id === order)!.label)}
                </Button>
              }
            >
              {ORDERS.map((o) => (
                <MenuItem key={o.id} onSelect={() => setOrder(o.id)}>
                  <Check size={13} className={o.id === order ? "" : "invisible"} aria-hidden />
                  {t(o.label)}
                </MenuItem>
              ))}
            </Menu>
            <label className="flex h-7 w-40 items-center gap-1.5 rounded-control border border-edge bg-raised px-2 text-[12.5px]">
              <Search size={13} className="text-muted" aria-hidden />
              <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Find a model")} aria-label={t("Find a model")} className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint" />
            </label>
          </div>
          {renderFiles(own, role)}
          {lib.error ? null : shown.length === 0 && !own.length && !hubDownloading && !lib.loading ? (
            <p className="flex items-center gap-2 py-5 text-[13px] text-muted">
              {filter === "downloads" ? <ArrowDownCircle size={14} aria-hidden /> : <Search size={14} aria-hidden />}
              {t(filter === "downloads" && !query ? "No downloads in progress" : "No matching models")}
            </p>
          ) : (
            LEVELS.map((level) => {
              const members = shown.filter((m) => m.role === level);
              if (!members.length) return null;
              return (
                <div key={level}>
                  <h2 className="px-1 text-[13px] font-semibold">{level} <span className="ml-1 font-normal text-muted">{members.length}</span></h2>
                  <CompactLibrary role={level} models={members} {...shared} />
                </div>
              );
            })
          )}
        </div>
      )}
    </>
  );
}

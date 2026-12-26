import { type ReactNode, useEffect, useEffectEvent, useRef, useState } from "react";
import { ArrowLeft, FolderPlus, HardDrive, Search, Trash2, X } from "lucide-react";
import { refreshModels } from "@/state/store";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Button, ConfirmDialog, IconButton } from "@/kit";
import { Group, NeedsApp, Row, type Say } from "./controls";
import { hostSend, useHostRead } from "./host";
import { levelChangeText, levelName, type LibraryModel, type Role } from "./library";
import type { Machine } from "./machine";
import {
  addPath,
  downloadBody,
  fitsRoles,
  FOUND_PATH,
  foundTransfers,
  inspectBody,
  levelUseFailure,
  measureBadges,
  mineDetail,
  parseMeasure,
  parseMine,
  parseRepos,
  readAdded,
  removedText,
  removeQuestion,
  repoBadges,
  searchPath,
  searchSaid,
  writeAdded,
  type Mine,
  type Repo,
  type RepoFiles,
} from "./modelSearch";
import { rankedGroups, readRanking } from "./popularity";
import { PopularModels, RepositoryRow } from "./PopularModels";
import huggingFace from "./model-icons/huggingface.svg";
import type { FileActions } from "./RepoFilesPane";
import { ModelLogo } from "./ModelLogo";
import { shellCall } from "./shell";
import type { Ask } from "./useModelLibrary";

// «Find more models» and «Your models» (ModelSearch.swift): search Hugging Face, download a repository's
// file with its SHA-256, add a .gguf from the Mac, and give a measured file to a level where it fits.

const keep = (v: unknown) => v;

export type RenderFiles = (files: Mine[], level?: string) => ReactNode;

export function FindModels({ machine, onChanged, discover, catalog, showFiles = true, children }: { children?: (actions: FileActions, files: Mine[], renderFiles: RenderFiles) => ReactNode; discover?: boolean; showFiles?: boolean; catalog?: LibraryModel[]; machine: Machine | null; onChanged: () => void }) {
  const t = useT();
  const lang = useLang();
  const [ranking, setRanking] = useState(readRanking);
  const [band, setBand] = useState(0);
  const [assignment, setAssignment] = useState<{ path: string; say: Say; pending?: boolean }>();
  const [following, setFollowing] = useState(false);
  const found = useHostRead(FOUND_PATH, keep, { on: following, every: 2000 });
  const transfers = foundTransfers(found.data);
  const busy = transfers?.some((x) => x.active) ?? false;
  if (busy !== following) setFollowing(busy);
  const [words, setWords] = useState("");
  const [query, setQuery] = useState("");
  const searchField = useRef<HTMLInputElement>(null);
  const searchId = useRef(0);
  const [repos, setRepos] = useState<Repo[]>([]);
  const [opened, setOpened] = useState("");
  const [searching, setSearching] = useState(false);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [started, setStarted] = useState<Record<string, boolean>>({});
  const [measured, setMeasured] = useState<Record<string, Pick<Mine, "measure" | "error">>>({});
  const [macSay, setMacSay] = useState<Say>(null);
  const [hubSay, setHubSay] = useState<Say>(null);
  const [searchSay, setSearchSay] = useState<Say>(null);
  const setSay = discover ? setHubSay : setMacSay;
  const [ask, setAsk] = useState<Ask | null>(null);
  const inspection = useRef({ active: "", pending: [] as Mine[], mounted: false });
  const pick = shellCall("pickFiles");

  // Inspect only copies shown in the active band or search results. The Mac page lists all copies.
  const visible = new Set(discover && !query && ranking ? rankedGroups(ranking)[band]?.map((r) => r.repo) : []);
  for (const result of repos) visible.add(result.repo);
  const rows = found.data === undefined ? [] : parseMine(found.data, discover ? [] : readAdded())
    .filter((row) => !discover || (row.repo && visible.has(row.repo)));
  // The host keeps catalog models out of /found. Match both publisher and repository.
  for (const { offer } of catalog ?? []) {
    if (!offer?.repo || !visible.has(offer.repo) || !offer.installed || offer.disconnected || !offer.path || rows.some((row) => row.path === offer.path)) continue;
    rows.push({ path: offer.path, file: offer.file, mmprojPath: offer.mmprojPath, repo: offer.repo, size: offer.size, added: false });
  }
  // Progress polls do not change the file list. Never launch llama-server again just because bytes arrived.
  const keyOf = (row: Mine) => JSON.stringify([row.path, row.mmprojPath, row.size, row.sha256]);
  const inventory = JSON.stringify(rows.map(keyOf).sort());
  const mine = rows.map((row) => ({ ...row, ...measured[keyOf(row)] }));

  // An inspection can start a llama-server. Replace the waiting list when the view changes,
  // but let the one request in flight finish before starting another, even across band changes.
  const listed = useEffectEvent(async () => {
    const queue = inspection.current;
    queue.pending = rows.filter((row) => keyOf(row) !== queue.active && !measured[keyOf(row)]?.measure);
    if (queue.active) return;
    while (queue.pending.length) {
      const row = queue.pending.shift()!;
      const key = keyOf(row);
      queue.active = key;
      const r = await hostSend("POST", "/models/inspect", inspectBody(row));
      queue.active = "";
      if (!queue.mounted) return;
      const m = r.ok ? parseMeasure(r.value) : undefined;
      const result = m ? { measure: m } : { error: (!r.ok && r.reason) || t("cannot be read") };
      setMeasured((all) => ({ ...all, [key]: result }));
    }
  });
  useEffect(() => {
    const queue = inspection.current;
    queue.mounted = true;
    void listed();
    return () => {
      queue.mounted = false;
      queue.pending = [];
    };
  }, [inventory]);

  const clearSearch = () => {
    searchId.current++;
    setWords("");
    setQuery("");
    setRepos([]);
    setSearching(false);
    setOpened("");
    setSearchSay(null);
    searchField.current?.focus();
  };
  const search = async () => {
    if (!words.trim() || searching) return;
    const id = ++searchId.current;
    setQuery(words.trim());
    setHubSay(null);
    setRepos([]);
    setOpened("");
    setSearching(true);
    setSearchSay({ text: t("Searching Hugging Face…") });
    const r = await hostSend("GET", searchPath(words));
    if (id !== searchId.current) return;
    const list = r.ok ? parseRepos(r.value) : [];
    setRepos(list);
    setSearching(false);
    setSearchSay(searchSaid(r.ok ? { ok: true, repos: list } : { ok: false, error: r.reason }, lang));
  };
  const download = async (files: RepoFiles, file: string) => {
    const body = downloadBody(files, file);
    if (!body) return;
    const key = `${files.repo}/${file}`;
    setErrors(s => { const clean = { ...s }; delete clean[key]; return clean; });
    setStarted((s) => ({ ...s, [key]: true }));
    const r = await hostSend("POST", "/models/download", body);
    if (r.ok) {
      if (transfers) setStarted((s) => ({ ...s, [key]: false }));
      found.reload();
    } else {
      setStarted((s) => ({ ...s, [key]: false }));
      const error = r.reason || t("Download not started.");
      setErrors(s => ({ ...s, [key]: error }));
      if (!discover) setSay({ text: error, problem: true });
    }
  };
  const pending = { ...started };
  for (const x of transfers ?? []) if (x.active) pending[x.key] = true;
  const issues: Record<string, string> = {};
  const progress: Record<string, { label: string; percent?: number; projector?: string }> = {};
  for (const x of transfers ?? []) {
    if (x.state === "failed") issues[x.key] = x.error || t("Download failed");
    if (x.active) progress[x.key] = { projector: x.projector, percent: x.percent, label: x.state === "verifying" ? t("Verifying and installing the downloaded files…")
      : x.percent === undefined ? t("Downloading…") : t("Downloading… {p}%", { p: x.percent }) };
  }
  const cancel = async (repo: string, file: string) => {
    const r = await hostSend("POST", "/models/download/cancel", { repo, file });
    if (!r.ok) setErrors(s => ({ ...s, [repo + "/" + file]: r.reason }));
    found.reload();
  };
  const actions = { onDownload: download, started: pending, onCheck: found.reload,
    machine: machine?.hfDiskFreeGB === undefined ? machine : { ...machine, diskFreeGB: machine.hfDiskFreeGB }, cancel, progress, issues: { ...issues, ...errors } };
  const addFile = async () => {
    const [path] = (await pick?.({ title: t("Add model file…"), filters: [{ name: "GGUF", extensions: ["gguf"] }] })) ?? [];
    if (!path) return;
    writeAdded(addPath(readAdded(), path));
    found.reload();
  };
  const giveTo = async (row: Mine, role: Role) => {
    if (assignment?.pending) return;
    setSay(null);
    setAssignment({ path: row.path, pending: true, say: { text: t("Switching Arc {level}…", { level: levelName(role) }) } });
    const r = await hostSend("POST", "/models/use", { role, gguf: row.path, ...(row.mmprojPath ? { mmproj: row.mmprojPath } : {}) });
    const message = r.ok ? { text: levelChangeText(r.value, levelName(role), row.file, lang) } : { text: levelUseFailure(r, lang), problem: true };
    setAssignment({ path: row.path, say: message });
    if (r.ok) void refreshModels();
    if (r.ok || r.status === 0) onChanged();
  };
  const remove = (row: Mine) => {
    const role = Object.entries(machine?.changed ?? {}).find(([, p]) => p === row.path)?.[0] as Role | undefined;
    const q = removeQuestion(row, role, lang);
    const forget = () => {
      writeAdded(readAdded().filter((p) => p !== row.path));
      setSay({ text: t("{name} removed from the list. The file stays on the Mac.", { name: row.file }) });
      found.reload();
      onChanged();
    };
    setAsk({
      ...q,
      danger: !row.added,
      then: async () => {
        if (row.added) {
          if (!role) return forget();
          const r = await hostSend("POST", "/models/use", { role, reset: true });
          return r.ok ? forget() : setSay({ text: t("Not removed: {why}", { why: r.reason }), problem: true });
        }
        const r = await hostSend("POST", "/models/remove", { gguf: row.path });
        setSay(removedText(row.file, r, lang));
        found.reload();
        onChanged();
      },
    });
  };

  const renderFiles: RenderFiles = (files, level) => (
    <>
      {!showFiles && macSay && <p role="status" className={macSay.problem ? "text-[13px] text-warn" : "text-[13px] text-ok"}>{macSay.text}</p>}
      {files.length > 0 && (
        <section aria-label={t("Your models")}>
          <h2 className="px-1 text-[13px] font-semibold">{t("Your models")}</h2>
          <div className="divide-y divide-line/55">
            {files.map((row) => (
              <div key={row.path} className="flex min-h-[60px] flex-wrap items-center gap-x-3 gap-y-2 px-1 py-2 text-[12.5px]">
                <ModelLogo model={{ name: row.file }} />
                <div className="min-w-0 flex-[1_1_214px] [overflow-wrap:anywhere]">
                  <p title={row.path} className="text-[13.5px] font-semibold">{row.file}</p>
                  <span className="inline-flex items-center gap-1 text-muted">
                    <HardDrive size={12} aria-hidden />
                    {mineDetail(row, lang) || t(row.added ? "Added from the Mac" : "Downloaded from Hugging Face")}
                  </span>
                </div>
                <div className="ml-auto flex flex-wrap items-center justify-end gap-1.5">
                  {fitsRoles(row.measure).filter(r => !level || levelName(r) === level).map((role) => (
                    machine?.changed?.[role] === row.path
                      ? <Badge key={role} tone="ok">Arc {levelName(role)}</Badge>
                      : <Button key={role} size="sm" disabled={assignment?.pending} onClick={() => void giveTo(row, role)}>
                          {t("Use for {level}", { level: levelName(role) })}
                        </Button>
                  ))}
                  {!row.borrowed && <IconButton disabled={assignment?.pending} label={t(row.added ? "Remove from the list" : "Remove from the Mac")} onClick={() => remove(row)}>
                    <Trash2 size={14} />
                  </IconButton>}
                </div>
                {assignment?.path === row.path && assignment.say && (
                  <p role="status" className={`w-full pl-[30px] ${assignment.pending ? "text-muted" : assignment.say.problem ? "text-warn" : "text-ok"}`}>{assignment.say.text}</p>
                )}
                {row.measure && <div className="flex w-full flex-wrap gap-1.5 pl-[30px]">
                  {measureBadges(row.measure, lang).map((b) => <Badge key={b.text} tone={b.tone}>{b.text}</Badge>)}
                </div>}
              </div>
            ))}
          </div>
        </section>
      )}
    </>
  );

  return (
    <>
      {!discover && children?.(actions, mine, renderFiles)}
      {discover && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h1 className="flex items-center gap-2 text-[20px] font-semibold tracking-tight">
            <img src={huggingFace} alt="" draggable={false} width={24} height={24} />
            {t("Hugging Face")}
          </h1>
          <form data-setting="modelSearch" className="flex h-8 min-w-0 flex-[1_1_214px] items-center gap-1 rounded-control border border-edge bg-raised px-1 focus-within:ring-2 focus-within:ring-accent data-[found=true]:bg-accent-soft/60 sm:max-w-[268px]"
            onSubmit={(e) => { e.preventDefault(); void search(); }}>
            <input ref={searchField} data-clear-on-escape={words || query ? "" : undefined} autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
              value={words} onChange={(e) => e.target.value ? setWords(e.target.value) : clearSearch()}
              onKeyDown={(e) => {
                if (e.key === "Escape" && (words || query)) { e.stopPropagation(); clearSearch(); }
              }}
              aria-label={t("Search Hugging Face")} placeholder={t("Search Hugging Face")}
              className="min-w-0 flex-1 pl-1.5 text-[13px] outline-none placeholder:text-muted" />
            {words && <IconButton label={t("Clear search")} onClick={clearSearch}><X size={14} /></IconButton>}
            <IconButton type="submit" disabled={!words.trim() || searching} label={t("Search")}><Search size={16} /></IconButton>
          </form>
        </div>
      )}
      {transfers?.filter((x) => x.active || x.state === "failed").map((x) => (
        <div key={x.key} role="status" className="flex flex-wrap justify-between gap-2 rounded-lg bg-panel px-3 py-2 text-[12.5px]">
          <span className="break-all font-medium">{x.key}</span>
          {x.active ? <span className="tabular-nums">{progress[x.key]?.label}</span>
            : <span className="text-warn">{x.error || t("Download failed")}</span>}
        </div>
      ))}
      {discover ? (
        <>
          {hubSay && <p role="status" className={hubSay.problem ? "text-[13px] text-warn" : "text-[13px] text-muted"}>{hubSay.text}</p>}
          {!query ? (
            <PopularModels
              ranking={ranking} onRanking={setRanking} band={band} onBand={setBand}
              mine={mine} onUse={giveTo} actions={actions} assignment={assignment}
            />
          ) : (
            <section className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h2 className="text-[13px] font-semibold [overflow-wrap:anywhere]">{t("Results for “{query}”", { query })}</h2>
                <Button size="sm" variant="quiet" data-setting="popularModels" onClick={clearSearch}>
                  <ArrowLeft size={14} aria-hidden />{t("Back to ranking")}
                </Button>
              </div>
              {searchSay && <p role="status" className={searchSay.problem ? "text-[13px] text-warn" : "text-[12.5px] text-muted"}>
                {searchSay.text}
              </p>}
              <div className="divide-y divide-line/55 border-t border-line/55">
                {repos.map((r) => (
                  <RepositoryRow key={r.repo} repo={r.repo} mine={mine} onUse={giveTo} assignment={assignment} actions={actions}
                    open={opened === r.repo} onToggle={() => setOpened(opened === r.repo ? "" : r.repo)}>
                    <span className="flex flex-wrap items-center gap-1.5">
                      {repoBadges(r, lang).slice(1).map((b) => <Badge key={b.text} tone={b.tone}>{b.text}</Badge>)}
                      {!r.licenseOk && <span>{t("To read: it is neither Apache 2.0 nor MIT.")}</span>}
                    </span>
                  </RepositoryRow>
                ))}
              </div>
              {!!repos.length && <p className="text-[12px] text-muted">{t("Only complete GGUF files with a SHA-256 are shown.")}</p>}
            </section>
          )}
        </>
      ) : showFiles && (
        <>
          <Group>
            <Row item="addModelFile" title={t("Local GGUF file")} detail={t("Choose a GGUF on this Mac to check which levels it fits.")} say={macSay}>
              {pick ? (
                <Button size="sm" onClick={() => void addFile()}>
                  <FolderPlus size={13} aria-hidden />
                  {t("Add model file…")}
                </Button>
              ) : (
                <NeedsApp />
              )}
            </Row>
          </Group>
          {renderFiles(mine)}
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} text={ask.text} action={ask.action} danger={ask.danger} onConfirm={ask.then} onClose={() => setAsk(null)} />}
    </>
  );
}

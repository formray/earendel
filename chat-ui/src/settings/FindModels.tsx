import { useEffect, useEffectEvent, useRef, useState } from "react";
import { FolderPlus, HardDrive, Search, Trash2 } from "lucide-react";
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
import { PopularModels, RepositoryCopies } from "./PopularModels";
import { RepoFilesPane } from "./RepoFilesPane";
import { shellCall } from "./shell";
import type { Ask } from "./useModelLibrary";

// «Find more models» and «Your models» (ModelSearch.swift): search Hugging Face, download a repository's
// file with its SHA-256, add a .gguf from the Mac, and give a measured file to a level where it fits.

const keep = (v: unknown) => v;

export function FindModels({ machine, onChanged, discover, catalog }: { discover?: boolean; catalog?: LibraryModel[]; machine: Machine | null; onChanged: () => void }) {
  const t = useT();
  const lang = useLang();
  const [ranking, setRanking] = useState(readRanking);
  const [band, setBand] = useState(0);
  const [assignment, setAssignment] = useState<{ path: string; say: Say }>();
  const [following, setFollowing] = useState(false);
  const found = useHostRead(FOUND_PATH, keep, { on: following, every: 2000 });
  const transfers = foundTransfers(found.data);
  const busy = transfers?.some((x) => x.active) ?? false;
  if (busy !== following) setFollowing(busy);
  const [words, setWords] = useState("");
  const [repos, setRepos] = useState<Repo[]>([]);
  const [opened, setOpened] = useState("");
  const [searching, setSearching] = useState(false);
  const [started, setStarted] = useState<Record<string, boolean>>({});
  const [measured, setMeasured] = useState<Record<string, Pick<Mine, "measure" | "error">>>({});
  const [macSay, setMacSay] = useState<Say>(null);
  const [hubSay, setHubSay] = useState<Say>(null);
  const setSay = discover ? setHubSay : setMacSay;
  const [ask, setAsk] = useState<Ask | null>(null);
  const inspection = useRef({ active: "", pending: [] as Mine[], mounted: false });
  const pick = shellCall("pickFiles");

  // Inspect only copies shown in the active band or search results. The Mac page lists all copies.
  const visible = new Set(discover && ranking ? rankedGroups(ranking)[band]?.map((r) => r.repo) : []);
  for (const result of repos) visible.add(result.repo);
  const rows = found.data === undefined ? [] : parseMine(found.data, discover ? [] : readAdded())
    .filter((row) => !discover || (row.repo && visible.has(row.repo)));
  // The host keeps catalog models out of /found. Match both publisher and repository.
  for (const { offer } of catalog ?? []) {
    if (!offer?.repo || !visible.has(offer.repo) || !offer.installed || offer.disconnected || !offer.path || rows.some((row) => row.path === offer.path)) continue;
    rows.push({ path: offer.path, file: offer.file, mmprojPath: offer.mmprojPath, repo: offer.repo, size: offer.size, added: false });
  }
  // Progress polls do not change the file list. Never launch llama-server again just because bytes arrived.
  const keyOf = (row: Mine) => JSON.stringify([row.path, row.mmprojPath, row.size]);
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

  const search = async () => {
    if (!words.trim() || searching) return;
    setSearching(true);
    setSay({ text: t("Searching Hugging Face…") });
    const r = await hostSend("GET", searchPath(words));
    const list = r.ok ? parseRepos(r.value) : [];
    setRepos(list);
    setOpened("");
    setSearching(false);
    setSay(searchSaid(r.ok ? { ok: true, repos: list } : { ok: false, error: r.reason }, lang));
  };
  const download = async (files: RepoFiles, file: string) => {
    const body = downloadBody(files, file);
    if (!body) return;
    const key = `${files.repo}/${file}`;
    setStarted((s) => ({ ...s, [key]: true }));
    const r = await hostSend("POST", "/models/download", body);
    if (r.ok) {
      if (transfers) setStarted((s) => ({ ...s, [key]: false }));
      found.reload();
    } else {
      setStarted((s) => ({ ...s, [key]: false }));
      setSay({ text: r.reason || t("Download not started."), problem: true });
    }
  };
  const pending = { ...started };
  for (const x of transfers ?? []) if (x.active) pending[x.key] = true;
  const actions = { onDownload: download, started: pending, onCheck: found.reload };
  const addFile = async () => {
    const [path] = (await pick?.({ title: t("Add model file…"), filters: [{ name: "GGUF", extensions: ["gguf"] }] })) ?? [];
    if (!path) return;
    writeAdded(addPath(readAdded(), path));
    found.reload();
  };
  const giveTo = async (row: Mine, role: Role) => {
    const r = await hostSend("POST", "/models/use", { role, gguf: row.path, ...(row.mmprojPath ? { mmproj: row.mmprojPath } : {}) });
    const message = r.ok ? { text: levelChangeText(r.value, levelName(role), row.file, lang) } : { text: levelUseFailure(r, lang), problem: true };
    if (discover) setAssignment({ path: row.path, say: message });
    else setSay(message);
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

  return (
    <>
      {transfers?.filter((x) => x.active || x.state === "failed").map((x) => (
        <div key={x.key} role="status" className="flex flex-wrap justify-between gap-2 rounded-lg bg-panel px-3 py-2 text-[12.5px]">
          <span className="break-all font-medium">{x.key}</span>
          {x.active ? <span className="tabular-nums">{x.state === "verifying" ? t("Verifying and installing the downloaded files…") : x.percent === undefined ? t("Downloading…") : t("Downloading… {p}%", { p: x.percent })}</span>
            : <span className="text-warn">{x.error || t("Download failed")}</span>}
        </div>
      ))}
      {discover ? (
        <>
          <PopularModels
            ranking={ranking} onRanking={setRanking} band={band} onBand={setBand}
            mine={mine} onUse={giveTo} actions={actions} assignment={assignment}
          />
          {hubSay && <p role="status" className={hubSay.problem ? "text-[13px] text-warn" : "text-[13px] text-muted"}>{hubSay.text}</p>}
          <Group>
            <Row
              item="modelSearch"
              title={t("Search Hugging Face")}
              detail={t("Only complete GGUF files with a SHA-256 are shown.")}
              below={
                <form
                  className="flex items-center gap-2"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void search();
                  }}
                >
                  <input
                    autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
                    value={words}
                    onChange={(e) => setWords(e.target.value)}
                    aria-label={t("Search Hugging Face")}
                    placeholder={t("Search Hugging Face: qwen, mistral, coder…")}
                    className="h-8 min-w-0 flex-1 rounded-control border border-edge bg-raised px-2 text-[13px] placeholder:text-faint focus-visible:outline-2 focus-visible:outline-accent"
                  />
                  <Button type="submit" size="md" disabled={searching}>
                    <Search size={13} aria-hidden />
                    {t("Search")}
                  </Button>
                </form>
              }
            />
            {repos.map((r) => (
              <Row
                key={r.repo}
                title={r.repo}
                detail={r.licenseOk ? undefined : t("To read: it is neither Apache 2.0 nor MIT.")}
                below={
                  <div className="space-y-2">
                    <span className="flex flex-wrap gap-1.5">
                      {repoBadges(r, lang).map((b) => (
                        <Badge key={b.text} tone={b.tone}>
                          {b.text}
                        </Badge>
                      ))}
                    </span>
                    <RepositoryCopies local={mine.filter((m) => m.repo === r.repo)} onUse={giveTo} assignment={assignment} />
                    {opened === r.repo && <RepoFilesPane key={r.repo} repo={r.repo} actions={actions} />}
                  </div>
                }
              >
                <Button size="sm" aria-expanded={opened === r.repo} onClick={() => setOpened(opened === r.repo ? "" : r.repo)}>
                  {t("File…")}
                </Button>
              </Row>
            ))}
          </Group>
        </>
      ) : (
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
          {mine.length > 0 && (
            <Group title={t("Your models")} footnote={t("Downloaded from Hugging Face or added from the Mac: “Use for” only where they fit.")}>
              {mine.map((row) => (
                <Row
                  key={row.path}
                  title={row.file}
                  detail={
                    <span title={row.path} className="inline-flex items-center gap-1">
                      <HardDrive size={12} aria-hidden />
                      {mineDetail(row, lang) || t(row.added ? "Added from the Mac" : "Downloaded from Hugging Face")}
                    </span>
                  }
                  below={
                    row.measure && (
                      <span className="flex flex-wrap gap-1.5">
                        {measureBadges(row.measure, lang).map((b) => (
                          <Badge key={b.text} tone={b.tone}>
                            {b.text}
                          </Badge>
                        ))}
                      </span>
                    )
                  }
                >
                  {fitsRoles(row.measure).map((role) => (
                    <Button key={role} size="sm" onClick={() => void giveTo(row, role)}>
                      {t("Use for {level}", { level: levelName(role) })}
                    </Button>
                  ))}
                  <IconButton label={t(row.added ? "Remove from the list" : "Remove from the Mac")} onClick={() => remove(row)}>
                    <Trash2 size={14} />
                  </IconButton>
                </Row>
              ))}
            </Group>
          )}
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} text={ask.text} action={ask.action} danger={ask.danger} onConfirm={ask.then} onClose={() => setAsk(null)} />}
    </>
  );
}

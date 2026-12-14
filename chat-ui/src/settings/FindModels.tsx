import { useEffect, useEffectEvent, useRef, useState } from "react";
import { ArrowDownToLine, FolderPlus, HardDrive, Search, Trash2 } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Button, ConfirmDialog, IconButton } from "@/kit";
import { Group, NeedsApp, Row, type Say } from "./controls";
import { hostSend, useHostRead } from "./host";
import { levelChangeText, levelName, type Role } from "./library";
import type { Machine } from "./machine";
import {
  addPath,
  downloadBody,
  downloadTitle,
  filesPath,
  fitsRoles,
  FOUND_PATH,
  inspectBody,
  levelUseFailure,
  measureBadges,
  mineDetail,
  parseFiles,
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
import { shellCall } from "./shell";
import type { Ask } from "./useModelLibrary";

// «Find more models» and «Your models» (ModelSearch.swift): search Hugging Face, download a repository's
// file with its SHA-256, add a .gguf from the Mac, and give a measured file to a level where it fits.

const keep = (v: unknown) => v;

export function FindModels({ machine, onChanged }: { machine: Machine | null; onChanged: () => void }) {
  const t = useT();
  const lang = useLang();
  const found = useHostRead(FOUND_PATH, keep);
  const [words, setWords] = useState("");
  const [repos, setRepos] = useState<Repo[]>([]);
  const [files, setFiles] = useState<RepoFiles | null>(null);
  const [started, setStarted] = useState<Record<string, boolean>>({});
  const [measured, setMeasured] = useState<Record<string, Pick<Mine, "measure" | "error">>>({});
  const [say, setSay] = useState<Say>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const round = useRef(0);
  const pick = shellCall("pickFiles");

  const mine = found.data === undefined ? [] : parseMine(found.data, readAdded()).map((row) => ({ ...row, ...measured[row.path] }));

  /** One file at a time: the engine starts a llama-server to measure each; a newer round stops an older one. */
  const measure = (rows: Mine[], turn: number, i = 0) => {
    const row = rows[i];
    if (!row || round.current !== turn) return;
    void hostSend("POST", "/models/inspect", inspectBody(row)).then((r) => {
      if (round.current !== turn) return;
      const m = r.ok ? parseMeasure(r.value) : undefined;
      setMeasured((all) => ({ ...all, [row.path]: m ? { measure: m } : { error: (!r.ok && r.reason) || t("cannot be read") } }));
      measure(rows, turn, i + 1);
    });
  };
  const listed = useEffectEvent((answer: unknown) => {
    round.current += 1;
    measure(parseMine(answer, readAdded()), round.current);
  });
  useEffect(() => {
    if (found.data !== undefined) listed(found.data);
  }, [found.data]);

  const search = async () => {
    if (!words.trim()) return;
    setSay({ text: t("Searching Hugging Face…") });
    const r = await hostSend("GET", searchPath(words));
    const list = r.ok ? parseRepos(r.value) : [];
    setRepos(list);
    setFiles(null);
    setSay(searchSaid(r.ok ? { ok: true, repos: list } : { ok: false, error: r.reason }, lang));
  };
  const openFiles = async (repo: string) => {
    const r = await hostSend("GET", filesPath(repo));
    const f = r.ok ? parseFiles(repo, r.value) : null;
    if (f) setFiles(f);
  };
  const download = async (file: string) => {
    const body = files && downloadBody(files, file);
    if (!body) return;
    const r = await hostSend("POST", "/models/download", body);
    setStarted((s) => ({ ...s, [file]: r.ok }));
    if (!r.ok) setSay({ text: r.reason || t("Download not started."), problem: true });
  };
  const addFile = async () => {
    const [path] = (await pick?.({ title: t("Add model file…"), filters: [{ name: "GGUF", extensions: ["gguf"] }] })) ?? [];
    if (!path) return;
    writeAdded(addPath(readAdded(), path));
    found.reload();
  };
  const giveTo = async (row: Mine, role: Role) => {
    const r = await hostSend("POST", "/models/use", { role, gguf: row.path, ...(row.mmprojPath ? { mmproj: row.mmprojPath } : {}) });
    setSay(r.ok ? { text: levelChangeText(r.value, levelName(role), row.file, lang) } : { text: levelUseFailure(r, lang), problem: true });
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
      <Group title={t("Find more models")} footnote={t("Search all of Hugging Face. Earendel measures every model for this Mac, but has not tested them.")}>
        <Row
          title={t("Search Hugging Face")}
          detail={t("GGUF files only. Not tested by Earendel: read the license before using them.")}
          say={say}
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
                className="h-8 w-[420px] max-w-full rounded-control border border-edge bg-raised px-2 text-[13px] placeholder:text-faint focus-visible:outline-2 focus-visible:outline-accent"
              />
              <Button type="submit" size="md">
                <Search size={13} aria-hidden />
                {t("Search")}
              </Button>
            </form>
          }
        >
          {pick ? (
            <Button size="sm" onClick={() => void addFile()}>
              <FolderPlus size={13} aria-hidden />
              {t("Add model file…")}
            </Button>
          ) : (
            <NeedsApp />
          )}
        </Row>
        {repos.map((r) => (
          <Row
            key={r.repo}
            title={r.repo}
            detail={r.licenseOk ? undefined : t("To read: it is neither Apache 2.0 nor MIT.")}
            below={
              <span className="flex flex-wrap gap-1.5">
                {repoBadges(r, lang).map((b) => (
                  <Badge key={b.text} tone={b.tone}>
                    {b.text}
                  </Badge>
                ))}
              </span>
            }
          >
            <Button size="sm" onClick={() => void openFiles(r.repo)}>
              {t("File…")}
            </Button>
          </Row>
        ))}
        {files?.files.map((f) => (
          <Row key={f.file} title={f.file} detail={t("{repo} · Hugging Face SHA-256 fingerprint, checked at the end", { repo: files.repo })}>
            <Button size="sm" disabled={started[f.file] === true} onClick={() => void download(f.file)}>
              <ArrowDownToLine size={13} aria-hidden />
              {started[f.file] === undefined ? downloadTitle(f.size, lang) : t(started[f.file] ? "Downloading…" : "Not started")}
            </Button>
          </Row>
        ))}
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
      {ask && <ConfirmDialog title={ask.title} text={ask.text} action={ask.action} danger={ask.danger} onConfirm={ask.then} onClose={() => setAsk(null)} />}
    </>
  );
}

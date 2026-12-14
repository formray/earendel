import { useEffect, useRef, useState } from "react";
import { ContextMenu } from "radix-ui";
import { ChevronRight, File, Folder, FolderOpen, RefreshCw, Search } from "lucide-react";
import { onBeforeQuit, shell, type QuitAnswer } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { cx, IconButton, menuContent, menuItem } from "@/kit";
import { api, toast, useStore } from "@/state/store";
import { copyText } from "@/ui/common";
import { project } from "../api";
import { DragEdge } from "../DragEdge";
import { chatJobs, isRunning, projectDir } from "../jobs";
import { closeTab, keepTab, useWorkspace } from "../store";
import type { ProjectEntry } from "@/contract";
import { AttachmentPreview } from "./AttachmentPreview";
import { closeAttachment, useAttachmentDoc } from "./attachment";
import { FilePreview } from "./FilePreview";
import { listRefusal, lockReason } from "./refusals";
import { SaveDialog } from "./SaveDialog";
import { saveAtQuit, saveQuestion, type SaveChoice } from "./saveQuestion";
import { parents, useFileSelection } from "./selection";
import { useDocument } from "./useDocument";
import { useProjectTree } from "./useProjectTree";

const SPLIT_KEY = "earendel.files.split";
const loadSplit = () => Math.min(0.8, Math.max(0.2, Number(localStorage.getItem(SPLIT_KEY)) || 0.58));

/**
 * Files (ProjectPanel.swift): the shown chat's project, the selected file's preview on the left and
 * the tree on the right; the filter narrows to a flat list; leaving an edited file asks first.
 */
export function FilesPanel() {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const id = conv?.conversation.id ?? null;
  const { path, open } = useFileSelection();
  const { tree, refresh } = useProjectTree(id, open);
  const { doc, edit, save, resolve, discard } = useDocument(id, path);
  /** A chat file shown read only (3.11), until another file is chosen or the chat changes. */
  const attachment = useAttachmentDoc((s) => (s.doc && s.doc.conversation === id && s.doc.over === path ? s.doc : null));
  const [query, setQuery] = useState("");
  const [answer, setAnswer] = useState<{ query: string; files: ProjectEntry[]; truncated: boolean } | null>(null);
  const [leaving, setLeaving] = useState<string | null>(null);
  const [quitting, setQuitting] = useState<{ answer: (quit: boolean) => void; running: boolean } | null>(null);
  const closing = useWorkspace((s) => s.closing === "files");
  /** A quit question still open; the app stays when Files goes away without an answer. */
  const pendingQuit = useRef<((quit: boolean) => void) | null>(null);
  const [split, setSplit] = useState(loadSplit);
  const splitBox = useRef<HTMLDivElement>(null);
  const arcWorking = chatJobs(conv).some(isRunning) || (tree.status === "ready" && tree.busy);

  const wanted = query.trim();
  const found = wanted && answer?.query === wanted ? answer : null;
  useEffect(() => {
    if (!id || !wanted) return;
    let live = true;
    const timer = setTimeout(() => {
      project.find(id, wanted).then(
        (r) => live && setAnswer({ query: wanted, files: r.entries.filter((e) => e.kind !== "folder"), truncated: r.truncated }),
        () => live && setAnswer({ query: wanted, files: [], truncated: false }),
      );
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [id, wanted]);

  useEffect(() => localStorage.setItem(SPLIT_KEY, String(split)), [split]);

  // Quitting with an edit asks first (row 3.12): Save or Don't Save answer "quit", Cancel "cancel".
  // Without an edit Files has no guard and the shell asks its own question. `running` is work anywhere.
  const dirty = doc.status === "open" && doc.dirty;
  useEffect(() => {
    if (!dirty) return;
    return onBeforeQuit(
      (o) =>
        new Promise<QuitAnswer>((done) => {
          const answer = (quit: boolean) => done(quit ? "quit" : "cancel");
          pendingQuit.current = answer;
          setQuitting({ answer, running: o.running });
        }),
    );
  }, [dirty]);
  useEffect(() => {
    const pending = pendingQuit;
    return () => pending.current?.(false);
  }, []);

  const select = (next: string) => {
    if (attachment) closeAttachment();
    if (next === path) return;
    if (doc.status === "open" && doc.dirty) return setLeaving(next);
    useFileSelection.setState((s) => ({ path: next, open: [...new Set([...s.open, ...parents(next)])] }));
  };
  const toggleFolder = (folder: string) => useFileSelection.setState((s) => ({ open: s.open.includes(folder) ? s.open.filter((f) => f !== folder) : [...s.open, folder] }));
  const dir = tree.status === "ready" ? tree.dir : projectDir(conv);
  const name = tree.status === "ready" ? tree.name : conv?.conversation.project;
  const fileName = path?.split("/").pop() ?? "";
  const go = (next: string) => useFileSelection.setState({ path: next });
  const answerLeave = (choice: SaveChoice) => {
    const next = leaving;
    setLeaving(null);
    if (!next || choice === "cancel") return;
    if (choice === "discard") {
      discard();
      go(next);
    } else void save().then((ok) => ok && go(next));
  };
  const answerQuit = async (choice: SaveChoice) => {
    const asked = quitting;
    setQuitting(null);
    pendingQuit.current = null;
    if (!asked) return;
    if (choice !== "save") return asked.answer(choice === "discard");
    asked.answer(await saveAtQuit(arcWorking, () => api().stop(id ?? ""), save));
  };
  const answerClose = (choice: SaveChoice) => {
    if (choice === "cancel") return keepTab();
    if (choice === "discard") {
      discard();
      return closeTab("files", { asked: true });
    }
    void save().then((ok) => (ok ? closeTab("files", { asked: true }) : keepTab()));
  };
  const question = (atQuit: boolean) =>
    saveQuestion(t, fileName, { quitting: atQuit, running: quitting?.running, arcWorking, locked: doc.status === "open" ? lockReason(t, doc, !atQuit && arcWorking) : null });

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-1 border-b border-line pr-1 pl-3">
        <span className="min-w-0 flex-1 truncate text-caption font-semibold text-accent" title={dir ?? undefined}>
          {name || t("No project")}
        </span>
        <IconButton label={t("Show the folder in Finder")} disabled={!dir || !shell()} onClick={() => dir && reveal(t, dir)}>
          <FolderOpen size={14} />
        </IconButton>
        <IconButton label={t("Refresh the file list")} onClick={refresh}>
          <RefreshCw size={13} />
        </IconButton>
      </div>
      {tree.status === "none" && !attachment ? (
        // No project yet (5.14): one empty state, without a preview column or a filter with nothing to filter.
        <div className="flex min-h-0 flex-1 items-center justify-center">
          <Quiet text={t("This chat has no project folder yet. When Arc creates files, you see them here.")} />
        </div>
      ) : (
        <div className="flex min-h-0 flex-1" ref={splitBox}>
          <div className="min-w-0 border-r border-line" style={{ width: `${split * 100}%` }}>
            {attachment ? <AttachmentPreview doc={attachment} /> : id && <FilePreview conversation={id} doc={doc} arcWorking={arcWorking} edit={edit} save={save} resolve={resolve} />}
          </div>
          <div className="relative flex min-w-0 flex-1 flex-col">
            <DragEdge side="left" label={t("Divider between preview and files")} onDrag={(d) => {
                const width = splitBox.current?.clientWidth ?? 0;
                if (width) setSplit((s) => Math.min(0.8, Math.max(0.2, s - d / width)));
              }} onReset={() => setSplit(0.58)} />
            <label className="m-2 flex h-7 shrink-0 items-center gap-1.5 rounded-control border border-edge bg-bg px-2 focus-within:border-accent">
              <Search size={13} className="shrink-0 text-faint" />
              <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Filter the files")} aria-label={t("Filter the project files")} className="min-w-0 flex-1 bg-transparent text-small outline-none" />
            </label>
            <div className="min-h-0 flex-1 overflow-y-auto pb-2" role="tree" aria-label={t("Project files")}>
              {tree.status === "loading" ? null : tree.status === "none" ? (
                <Quiet text={t("This chat has no project folder yet. When Arc creates files, you see them here.")} />
              ) : tree.status === "failed" ? (
                <Quiet text={listRefusal(t, tree.httpStatus, tree.code)} />
              ) : found ? (
                found.files.length ? (
                  <>
                    {found.files.map((e) => <Row key={e.path} entry={e} label={e.path} depth={0} selected={e.path === path} dir={dir} onSelect={select} />)}
                    {found.truncated && <Quiet text={t("More files match than are listed: narrow the filter.")} />}
                  </>
                ) : (
                  <Quiet text={t("No file matches the filter.")} />
                )
              ) : !tree.levels[""]?.length ? (
                <Quiet text={t("The project folder is empty.")} />
              ) : (
                <>
                  <Level folder="" depth={0} levels={tree.levels} open={open} selected={path} dir={dir} onSelect={select} onToggle={toggleFolder} />
                  {tree.truncated && <Quiet text={t("A folder holds more entries than are listed.")} />}
                </>
              )}
            </div>
          </div>
        </div>
      )}
      {leaving && <SaveDialog question={question(false)} onAnswer={answerLeave} />}
      {closing && <SaveDialog question={question(false)} onAnswer={answerClose} />}
      {quitting && <SaveDialog question={question(true)} onAnswer={(c) => void answerQuit(c)} />}
    </div>
  );
}

function Level({ folder, depth, levels, open, selected, dir, onSelect, onToggle }: {
  folder: string;
  depth: number;
  levels: Record<string, ProjectEntry[]>;
  open: readonly string[];
  selected: string | null;
  dir: string | null;
  onSelect: (path: string) => void;
  onToggle: (folder: string) => void;
}) {
  return (
    <>
      {(levels[folder] ?? []).map((e) =>
        e.kind === "folder" ? (
          <div key={e.path} role="treeitem" aria-expanded={open.includes(e.path)}>
            <Row entry={e} depth={depth} selected={false} dir={dir} expanded={open.includes(e.path)} onSelect={() => onToggle(e.path)} />
            {open.includes(e.path) && <Level folder={e.path} depth={depth + 1} levels={levels} open={open} selected={selected} dir={dir} onSelect={onSelect} onToggle={onToggle} />}
          </div>
        ) : (
          <Row key={e.path} entry={e} depth={depth} selected={e.path === selected} dir={dir} onSelect={onSelect} />
        ),
      )}
    </>
  );
}

function Row({ entry, label, depth, selected, expanded, dir, onSelect }: {
  entry: ProjectEntry;
  label?: string;
  depth: number;
  selected: boolean;
  expanded?: boolean;
  dir: string | null;
  onSelect: (path: string) => void;
}) {
  const t = useT();
  const folder = entry.kind === "folder";
  const absolute = dir ? `${dir}/${entry.path}` : entry.path;
  const s = shell();
  return (
    <ContextMenu.Root>
      <ContextMenu.Trigger asChild>
        <button
          type="button"
          role={folder ? undefined : "treeitem"}
          aria-selected={folder ? undefined : selected}
          onClick={() => onSelect(entry.path)}
          title={entry.path}
          className={cx("flex h-6 w-full min-w-0 items-center gap-1.5 pr-2 text-left text-small", selected ? "bg-accent-soft text-ink" : "hover:bg-panel")}
          style={{ paddingLeft: 8 + depth * 14 }}
        >
          {folder ? <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", expanded && "rotate-90")} /> : <span className="w-3 shrink-0" />}
          {folder ? <Folder size={13} className="shrink-0 text-accent" /> : <File size={13} className="shrink-0 text-muted" />}
          <span className="truncate">{label ?? entry.name}</span>
        </button>
      </ContextMenu.Trigger>
      <ContextMenu.Portal>
        <ContextMenu.Content className={menuContent}>
          {!folder && (
            <ContextMenu.Item className={menuItem} onSelect={() => onSelect(entry.path)}>
              {t("Preview")}
            </ContextMenu.Item>
          )}
          {!folder && (
            <ContextMenu.Item className={menuItem} disabled={!entry.openable || !s} onSelect={() => void s?.openPath(absolute).catch(() => toast(t("“{name}” cannot be opened: it is no longer there.", { name: entry.name })))}>
              {t("Open")}
            </ContextMenu.Item>
          )}
          <ContextMenu.Item className={menuItem} disabled={!s} onSelect={() => reveal(t, absolute)}>
            {t("Show in Finder")}
          </ContextMenu.Item>
          <ContextMenu.Item className={menuItem} onSelect={() => void copyText(absolute)}>
            {t("Copy the path")}
          </ContextMenu.Item>
        </ContextMenu.Content>
      </ContextMenu.Portal>
    </ContextMenu.Root>
  );
}

/** Shows a project file or folder in the Finder (the desktop shell only); one no longer there is said in a toast. */
function reveal(t: (text: string) => string, path: string) {
  void shell()?.revealInFinder(path).catch(() => toast(t("The Finder cannot show it: it is no longer there.")));
}

function Quiet({ text }: { text: string }) {
  return <p className="px-4 py-6 text-center text-small text-faint">{text}</p>;
}

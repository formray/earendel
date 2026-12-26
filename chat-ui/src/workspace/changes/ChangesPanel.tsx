import { useState } from "react";
import { ChevronRight, ChevronsDownUp, FileMinus, FilePen, FilePlus, FolderOpen, RotateCcw, Search } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { useStore } from "@/state/store";
import { revealFile } from "../files/selection";
import { jobUndo } from "../api";
import { jobRequest } from "../jobs";
import type { UndoSource } from "../undo/source";
import { UndoDialog } from "../undo/UndoDialog";
import { matchesPath } from "./diff";
import { DiffView } from "./DiffView";
import { nameAndFolder, type ChangeRow } from "./rows";
import { useChanges } from "./useChanges";

const OP_ICON = { added: FilePlus, modified: FilePen, deleted: FileMinus } as const;
const OP_TONE = { added: "text-ok", modified: "text-accent", deleted: "text-bad" } as const;

/**
 * Changes (UndoJob.swift's ChangesPanelView): what Arc's last job in the project changed, before
 * that job → now, a row per file; a row opens its diff in place, several at once.
 */
export function ChangesPanel() {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const changes = useChanges((job) => (conv ? jobRequest(conv, job) : ""));
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string[]>([]);
  const [undoing, setUndoing] = useState<UndoSource | null>(null);

  const rows = changes.kind === "rows" ? changes.rows : [];
  const shown = rows.filter((r) => matchesPath(r.path, query));
  const open = expanded.filter((p) => rows.some((r) => r.path === p));
  const request = changes.kind === "rows" ? changes.request : "";

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="shrink-0 space-y-2 px-3 pt-2.5 pb-2">
        <div className="flex items-center gap-2">
          <div className="min-w-0 flex-1">
            <p className="truncate text-small font-semibold">{t("Before Arc’s last job → now")}</p>
            {request && (
              <p className="truncate text-caption text-muted" title={request}>
                {t("“{request}”", { request: request.length > 120 ? request.slice(0, 120) + "…" : request })}
              </p>
            )}
          </div>
          {changes.kind === "rows" && (
            <button type="button" onClick={() => setUndoing(jobUndo(changes.job.id, changes.job.project_dir, changes.review?.job_id ?? changes.review?.redo?.job_id ?? changes.job.id))} className="inline-flex shrink-0 items-center gap-1 rounded-button px-2 py-1 text-small text-accent hover:bg-panel">
              <RotateCcw size={12} />
              {t("Undo this job…")}
            </button>
          )}
        </div>
        <div className="flex items-center gap-2">
          <label className="flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-control border border-edge bg-bg px-2 focus-within:border-accent">
            <Search size={13} className="shrink-0 text-faint" />
            <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Search a file")} aria-label={t("Search the changed files")} className="min-w-0 flex-1 bg-transparent text-small outline-none" />
          </label>
          <button type="button" disabled={!open.length} onClick={() => setExpanded([])} className="inline-flex shrink-0 items-center gap-1 rounded-button px-2 py-1 text-caption text-accent hover:bg-panel disabled:opacity-40">
            <ChevronsDownUp size={13} />
            {t("Collapse all")}
          </button>
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-line">
        {changes.kind === "message" ? (
          <p className="p-6 text-center text-small text-faint">{changes.text}</p>
        ) : !rows.length ? (
          <p className="p-6 text-center text-small text-faint">{t("No changes")}</p>
        ) : !shown.length ? (
          <p className="px-3 py-2 text-caption text-muted">{t("No file matches the search.")}</p>
        ) : (
          <ul>
            {shown.map((row) => (
              <FileRow key={row.path} row={row} expanded={open.includes(row.path)} onToggle={() => setExpanded(open.includes(row.path) ? open.filter((p) => p !== row.path) : [...open, row.path])} />
            ))}
          </ul>
        )}
      </div>
      {undoing && <UndoDialog source={undoing} onClose={() => setUndoing(null)} />}
    </div>
  );
}

function FileRow({ row, expanded, onToggle }: { row: ChangeRow; expanded: boolean; onToggle: () => void }) {
  const t = useT();
  const { name, folder } = nameAndFolder(row.path);
  const Icon = OP_ICON[row.op];
  return (
    <li>
      <div className="group/row flex h-7 items-center gap-1.5 pr-2 pl-2 hover:bg-panel">
        <button type="button" aria-expanded={expanded} onClick={onToggle} className="flex min-w-0 flex-1 items-center gap-1.5 text-left text-small" title={row.path}>
          <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", expanded && "rotate-90")} />
          <Icon size={13} className={cx("shrink-0", OP_TONE[row.op])} />
          <span className="truncate">{name}</span>
          {folder && <span className="min-w-0 truncate text-caption text-faint">{folder}</span>}
        </button>
        <span className="shrink-0 font-mono text-caption tabular-nums">
          {row.plus > 0 && <span className="text-ok">+{row.plus}</span>} {row.minus > 0 && <span className="text-bad">−{row.minus}</span>}
        </span>
        {row.op !== "deleted" && (
          <button type="button" aria-label={t("Show the file in Files")} title={t("Show the file in Files")} onClick={() => revealFile(row.path)} className="shrink-0 rounded-chip p-0.5 text-faint opacity-0 group-hover/row:opacity-100 hover:text-accent focus-visible:opacity-100">
            <FolderOpen size={13} />
          </button>
        )}
      </div>
      {expanded && <DiffView row={row} />}
    </li>
  );
}

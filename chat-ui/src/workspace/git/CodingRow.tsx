// Ported from Hermes Agent (MIT, Nous Research), apps/desktop/src/app/chat/composer/status-stack/coding-row.tsx.
import { useEffect, useState } from "react";
import { EllipsisVertical, GitBranch } from "lucide-react";
import type { GitStatus, GitWorktree } from "@/contract";
import { plural, useLang, useT } from "@/i18n/i18n";
import { cx, Menu, MenuItem, MenuLabel, MenuSeparator } from "@/kit";
import { toast } from "@/state/store";
import { gitErrorText } from "./branch";
import { CommitDialog } from "./CommitDialog";
import { MergeDialog } from "./MergeDialog";
import { folderKey, openWorktreeDialog, refreshStatus, refreshWorktrees, switchBranch, useGit } from "./store";

/** Where «Branch off» can start: the current branch first, then the default one, deduped; HEAD when neither is known. */
export function branchTargets(s: Pick<GitStatus, "branch" | "default_branch" | "detached">): { base?: string; branch?: string }[] {
  const current = s.detached ? null : (s.branch ?? null);
  const out: { base?: string; branch?: string }[] = [];
  if (current) out.push({ base: current, branch: current });
  if (s.default_branch && s.default_branch !== current) out.push({ base: s.default_branch, branch: s.default_branch });
  if (out.length === 0) out.push({});
  return out;
}

/**
 * The other worktrees of the repository to jump into: not this folder's own, not a detached one, and not one
 * that is no Earendel folder (`project` empty: the person's own checkout of a repository added in place).
 */
export function otherWorktrees(s: Pick<GitStatus, "project">, worktrees: GitWorktree[]) {
  return worktrees.filter((w) => w.project && w.project !== s.project && !w.detached && w.branch);
}

/**
 * The composer's coding row: the folder's branch, its changes against HEAD and its distance from
 * upstream, and a menu to branch off into a new worktree, switch to the default branch, jump into
 * another worktree or commit. Hidden when the folder is not a git repository. It reads the status
 * when it mounts or its folder changes; the app refreshes it on events (`refreshStatus`).
 */
export function CodingRow({ project, conversation, onOpenWorktree }: { project?: string; conversation?: string; onOpenWorktree: (project: string) => void }) {
  const t = useT();
  const lang = useLang();
  const key = folderKey({ project, conversation });
  const status = useGit((s) => s.status[key]);
  const worktrees = useGit((s) => s.worktrees[key]);
  const [committing, setCommitting] = useState(false);
  const [merging, setMerging] = useState(false);
  const repo = !!status?.repo;

  useEffect(() => {
    void refreshStatus(key);
  }, [key]);
  useEffect(() => {
    if (repo) void refreshWorktrees(key);
  }, [key, repo]);

  // No git on this Mac (the host found none of its binaries): the row says so once, instead of a branch.
  if (status?.git_missing)
    return (
      <div data-slot="coding-row" data-git-missing className="flex min-h-7 min-w-0 items-center gap-1.5 border-b border-line px-3.5 py-1 text-[12px] text-muted">
        <GitBranch size={13} className="shrink-0 text-faint" aria-hidden />
        <span className="min-w-0 truncate" title={t("Git is not installed on this Mac: install Apple's Command Line Tools to use branches and worktrees.")}>
          {t("Git is not installed on this Mac: install Apple's Command Line Tools to use branches and worktrees.")}
        </span>
      </div>
    );
  if (!status?.repo) return null;

  const here = status.project;
  const current = status.detached ? null : (status.branch ?? null);
  const label = status.detached ? t("detached") : (status.branch ?? t("No branch"));
  const switchTarget = current && status.default_branch && status.default_branch !== current ? status.default_branch : null;
  const others = otherWorktrees(status, worktrees ?? []);
  const lines = status.added > 0 || status.removed > 0;
  const untrackedOnly = !lines && status.untracked > 0;
  const counted = status.ahead > 0 || status.behind > 0;
  // A lane merges into its project; a project worked in place in the person's own repository (its main
  // checkout is outside the projects: no project id) merges into their checked-out branch.
  const mergeable = status.lane || (worktrees ?? []).some((w) => w.is_main && !w.project);
  // Where the merge lands, named before it runs: the project's branch, or the one checked out in the person's own folder.
  const mergeTarget = (worktrees ?? []).find((w) => (status.lane ? w.project === status.main_project : w.is_main && !w.project))?.branch ?? null;

  const switchTo = async (branch: string) => {
    try {
      await switchBranch(here, branch);
    } catch (e) {
      toast(gitErrorText(e, t, t("Could not switch to {branch}", { branch })));
    }
  };

  return (
    <div data-slot="coding-row" className="flex min-h-7 min-w-0 items-center gap-1.5 border-b border-line px-3.5 py-1 text-[12px] text-muted">
      <GitBranch size={13} className="shrink-0 text-ok" aria-hidden />
      <span className="min-w-0 truncate" title={label}>
        {label}
      </span>
      <Menu
        align="end"
        label={t("Branch actions")}
        trigger={
          <button type="button" aria-label={t("Branch actions")} className="focus-ring flex h-5 w-5 shrink-0 items-center justify-center rounded-button text-faint hover:bg-panel hover:text-ink">
            <EllipsisVertical size={13} aria-hidden />
          </button>
        }
      >
        <MenuLabel>{t("New branch")}</MenuLabel>
        {branchTargets(status).map((target) => (
          <MenuItem key={target.base ?? "HEAD"} onSelect={() => openWorktreeDialog(here, { base: target.base })}>
            <span className="truncate">{target.branch ? t("Branch off from {branch}", { branch: target.branch }) : t("New branch")}</span>
          </MenuItem>
        ))}
        {switchTarget && (
          <MenuItem onSelect={() => void switchTo(switchTarget)}>
            <span className="truncate">{t("Switch to {branch}", { branch: switchTarget })}</span>
          </MenuItem>
        )}
        <MenuSeparator />
        <MenuLabel>{t("Worktrees")}</MenuLabel>
        {others.map((w) => (
          <MenuItem key={w.project} onSelect={() => onOpenWorktree(w.project)}>
            <span className="truncate">{w.branch}</span>
          </MenuItem>
        ))}
        <MenuItem onSelect={() => openWorktreeDialog(here)}>{t("New worktree")}</MenuItem>
        <MenuItem onSelect={() => openWorktreeDialog(here, { convert: true })}>{t("Open an existing branch")}</MenuItem>
        <MenuSeparator />
        <MenuItem disabled={status.changed === 0 && status.untracked === 0} onSelect={() => setCommitting(true)}>
          {t("Commit…")}
        </MenuItem>
        {mergeable && (
          <MenuItem disabled={status.detached} onSelect={() => setMerging(true)}>
            {t("Merge into main…")}
          </MenuItem>
        )}
      </Menu>
      {counted && (
        <span className="ml-auto flex shrink-0 items-center gap-1.5 tabular-nums">
          {status.ahead > 0 && <span title={plural(lang, status.ahead, "1 commit ahead", "{n} commits ahead")}>↑{status.ahead}</span>}
          {status.behind > 0 && <span title={plural(lang, status.behind, "1 commit behind", "{n} commits behind")}>↓{status.behind}</span>}
        </span>
      )}
      {lines ? (
        <span className={cx("shrink-0 tabular-nums", !counted && "ml-auto")}>
          <span className="text-ok">+{status.added}</span> <span className="text-bad">−{status.removed}</span>
        </span>
      ) : untrackedOnly ? (
        <span className={cx("shrink-0 text-warn", !counted && "ml-auto")}>{plural(lang, status.untracked, "1 untracked", "{n} untracked")}</span>
      ) : null}
      {committing && <CommitDialog project={here} onClose={() => setCommitting(false)} />}
      {merging && <MergeDialog project={here} branch={current} target={mergeTarget} onClose={() => setMerging(false)} />}
    </div>
  );
}

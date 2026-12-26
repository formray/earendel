// The lanes of a project in the sidebar, after Hermes Agent (MIT, Nous Research),
// apps/desktop/src/app/chat/sidebar/projects/workspace-group.tsx and workspace-header.tsx.
import { useEffect, useState } from "react";
import { DropdownMenu } from "radix-ui";
import { EyeOff, FolderSearch, GitBranch, GitBranchPlus, GitFork, GitMerge, GitPullRequestArrow, MoreHorizontal, Plus, SquarePen, Trash2 } from "lucide-react";
import type { Conversation, GitStatus, GitWorktree } from "@/contract";
import { shell } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { cx, IconButton, MenuItem, menuContent, MenuSeparator } from "@/kit";
import { chatId, hideLane, isLane, laneHome, laneSlug, sectionOf, showLane, useHiddenLanes } from "@/state/lanes";
import { chatProject, newChatIn, toggleProject, useFoldedProjects, type ProjectId } from "@/state/projects";
import { toast } from "@/state/store";
import { MergeDialog } from "@/workspace/git/MergeDialog";
import { RemoveWorktreeDialog } from "@/workspace/git/RemoveWorktreeDialog";
import { onLaneOpened, openWorktreeDialog, refreshStatus, refreshWorktrees, useGit } from "@/workspace/git/store";

/** The chats of a project's own folder (not in one of its lanes): what the project's section lists first. */
export function useOwnChats(items: Conversation[]): Conversation[] {
  return items.filter((c) => !isLane(chatProject(c)));
}

/** The lanes of `project` the sidebar shows: git's first (as it lists them), then any a chat still names. */
export function lanesOf(project: ProjectId, trees: GitWorktree[] | undefined, chats: Record<string, Conversation[]>, hidden: string[]): { id: string; tree?: GitWorktree }[] {
  const out: { id: string; tree?: GitWorktree }[] = [];
  for (const w of trees ?? []) if (w.project && isLane(w.project) && laneHome(w.project) === project && !out.some((l) => l.id === w.project)) out.push({ id: w.project, tree: w });
  for (const id of Object.keys(chats)) if (!out.some((l) => l.id === id)) out.push({ id });
  return out.filter((l) => !hidden.includes(l.id) || chats[l.id]?.length);
}

/** The branch a lane of `project` merges into: the one checked out in the project's own folder. */
export function homeBranch(project: ProjectId, trees: GitWorktree[] | undefined): string | null {
  return trees?.find((w) => w.project && !isLane(w.project) && sectionOf(w.project) === project)?.branch ?? null;
}

/**
 * A project's lanes under its own chats (Hermes: repo → lane → chats): each with its branch, «+» for a new
 * chat working in it, and a menu to merge it into the project's branch, show it in the Finder, hide it or
 * remove it. Git is read when the project shows; a project that is not a repository has none.
 */
export function ProjectLanes({ project, items, renderRows }: { project: ProjectId; items: Conversation[]; renderRows: (items: Conversation[]) => React.ReactNode }) {
  const trees = useGit((s) => s.worktrees[project]);
  const hidden = useHiddenLanes((s) => s.ids);
  useEffect(() => {
    void refreshWorktrees(project);
  }, [project]);
  const chats: Record<string, Conversation[]> = {};
  for (const c of items) {
    const p = chatProject(c);
    if (isLane(p)) (chats[p] ??= []).push(c);
  }
  const lanes = lanesOf(project, trees, chats, hidden);
  if (!lanes.length) return null;
  const target = homeBranch(project, trees);
  return (
    <div data-slot="project-lanes" className="flex flex-col gap-0.5">
      {lanes.map((l) => (
        <LaneRow key={l.id} lane={l.id} tree={l.tree} target={target} items={chats[l.id] ?? []} renderRows={renderRows} />
      ))}
    </div>
  );
}

function LaneRow({ lane, tree, target, items, renderRows }: { lane: string; tree?: GitWorktree; target: string | null; items: Conversation[]; renderRows: (items: Conversation[]) => React.ReactNode }) {
  const t = useT();
  const folded = useFoldedProjects();
  const open = !folded.includes(lane);
  const [menu, setMenu] = useState(false);
  const [merging, setMerging] = useState(false);
  const [removing, setRemoving] = useState(false);
  const branch = tree?.branch ?? null;
  const name = branch ?? laneSlug(lane);
  // Gone from git (removed outside Earendel): its chats stay listed, with nothing to merge or remove.
  const gone = !tree;
  const hide = () => {
    hideLane(lane);
    toast(t("“{name}” is hidden from the sidebar. Its folder stays on this Mac.", { name }), { label: t("Undo"), run: () => showLane(lane) });
  };
  return (
    <div data-lane={lane}>
      <div
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu(true);
        }}
        className="group/lane flex items-center rounded-lg hover:bg-raised"
      >
        <button type="button" aria-expanded={open} onClick={() => toggleProject(lane)} title={tree?.path ? `${name}\n${tree.path}` : name} className="flex min-w-0 flex-1 items-center gap-1.5 py-(--row-y) leading-[18px] pr-1 pl-2 text-left text-[12.5px] text-muted hover:text-ink">
          <GitBranch size={13} className={cx("shrink-0", gone ? "text-faint" : "text-ok")} aria-hidden />
          <LaneLabel label={name} />
        </button>
        <DropdownMenu.Root open={menu} onOpenChange={setMenu}>
          <DropdownMenu.Trigger asChild>
            <button type="button" aria-label={t("Worktree actions")} className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded text-faint opacity-0 group-hover/lane:opacity-100 hover:text-ink focus:opacity-100 data-[state=open]:opacity-100">
              <MoreHorizontal size={14} />
            </button>
          </DropdownMenu.Trigger>
          <DropdownMenu.Portal>
            <DropdownMenu.Content align="start" className={cx(menuContent, "min-w-56")}>
              <MenuItem onSelect={() => newChatIn(lane)}>
                <SquarePen size={14} />
                {t("New chat in this worktree")}
              </MenuItem>
              <MenuSeparator />
              <MenuItem disabled={gone || !branch} onSelect={() => setMerging(true)}>
                <GitMerge size={14} />
                {target ? t("Merge into {branch}…", { branch: target }) : t("Merge into main…")}
              </MenuItem>
              <MenuItem disabled={!tree?.path || !shell()} onSelect={() => void shell()?.revealInFinder(tree!.path).catch(() => toast(t("The Finder cannot show it: it is no longer there.")))}>
                <FolderSearch size={14} />
                {t("Show in Finder")}
              </MenuItem>
              <MenuSeparator />
              <MenuItem disabled={items.length > 0} onSelect={hide}>
                <EyeOff size={14} />
                {t("Hide from the sidebar")}
              </MenuItem>
              <MenuItem danger disabled={gone} onSelect={() => setRemoving(true)}>
                <Trash2 size={14} />
                {t("Remove worktree…")}
              </MenuItem>
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
        <IconButton label={t("New chat in “{name}”", { name })} onClick={() => newChatIn(lane)} className="mr-1 h-6 w-6 opacity-0 group-hover/lane:opacity-100 focus:opacity-100">
          <Plus size={14} />
        </IconButton>
      </div>
      {open && items.length > 0 && <div className="ml-[13px] border-l border-line pl-1.5">{renderRows(items)}</div>}
      {merging && <MergeDialog project={lane} branch={branch} target={target} onClose={() => setMerging(false)} />}
      {removing && <RemoveWorktreeDialog project={lane} onHide={hide} onClose={() => setRemoving(false)} />}
    </div>
  );
}

/**
 * Branch names often share a long head (`earendel/fix-the-…`): the tail, which tells two lanes apart, stays and
 * the head is cut (Hermes' LaneLabel).
 */
function LaneLabel({ label }: { label: string }) {
  const tail = Math.min(14, Math.floor(label.length / 2));
  return (
    <span className="flex min-w-0 overflow-hidden">
      <span className="truncate">{label.slice(0, label.length - tail)}</span>
      <span className="shrink-0 whitespace-pre">{label.slice(label.length - tail)}</span>
    </span>
  );
}

/**
 * The git part of a project's menu (⋯ and right-click on its row, and the entered project's header): a new
 * worktree (the dialog picks its base branch; a folder that is not a repository becomes one with its first
 * commit), an existing branch, and the merge of a project worked on in place in the person's own repository.
 * Read when the menu opens. Without git on this Mac it says so instead.
 */
export function ProjectGitItems({ project, onMerge }: { project: ProjectId; onMerge: (m: { branch: string | null; target: string | null }) => void }) {
  const t = useT();
  const status: GitStatus | undefined = useGit((s) => s.status[project]);
  const trees = useGit((s) => s.worktrees[project]);
  useEffect(() => {
    void refreshStatus(project);
    void refreshWorktrees(project);
  }, [project]);
  if (status?.git_missing)
    return (
      <MenuItem disabled>
        <GitBranch size={14} />
        <span className="whitespace-normal">{t("Git is not installed on this Mac: install Apple's Command Line Tools to use branches and worktrees.")}</span>
      </MenuItem>
    );
  // In place in the person's own repository: its main checkout is outside the projects (no project id).
  const theirs = trees?.find((w) => w.is_main && !w.project);
  return (
    <>
      <MenuItem onSelect={() => openWorktreeDialog(project)}>
        <GitBranchPlus size={14} />
        {t("New worktree…")}
      </MenuItem>
      {status?.repo && !status.lane && (
        <MenuItem onSelect={() => openWorktreeDialog(project, { pair: true })}>
          <GitFork size={14} />
          {t("Coordinate two agents…")}
        </MenuItem>
      )}
      {status?.repo && (
        <MenuItem onSelect={() => openWorktreeDialog(project, { convert: true })}>
          <GitPullRequestArrow size={14} />
          {t("Open an existing branch…")}
        </MenuItem>
      )}
      {theirs && (
        <MenuItem disabled={status?.detached} onSelect={() => onMerge({ branch: status?.branch ?? null, target: theirs.branch ?? null })}>
          <GitMerge size={14} />
          {theirs.branch ? t("Merge into {branch}…", { branch: theirs.branch }) : t("Merge into main…")}
        </MenuItem>
      )}
    </>
  );
}

/** A lane opened from the dialog (sidebar, composer, project menu): a new chat working in it, its project unfolded. */
export function useLaneChats() {
  useEffect(
    () =>
      onLaneOpened((opened) => {
        const id = chatId(opened.project);
        const home = laneHome(id) ?? id;
        void refreshWorktrees(home);
        newChatIn(id);
      }),
    [],
  );
}

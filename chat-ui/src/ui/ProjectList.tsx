import { useState } from "react";
import { create } from "zustand";
import { DropdownMenu } from "radix-ui";
import { Activity, Archive, ArrowDown, ArrowLeft, GripVertical, List, ArrowDownAZ, ArrowUp, Check, CheckCheck, ChevronDown, ChevronRight, ChevronsDownUp, Clock, ChevronsUpDown, Folder as FolderIcon, FolderOpen, FolderPlus, FolderRoot, FolderSearch, Layers, ListFilter, MessageSquare, MoreHorizontal, Pencil, Plus, RotateCcw, SquarePen, Trash2 } from "lucide-react";
import type { Conversation } from "@/contract";
import { shell } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { choose, useDraftChoice } from "@/state/choice";
import { forgetTemporary, isTemporary } from "@/state/temporary";
import { DEFAULT_VIEW, isCustom, setListView, useListView, type ListView } from "@/state/listView";
import { isUnread } from "@/state/read";
import { pref, setPref, usePref } from "@/settings/prefs";
import {
  chatProject, enterProject, foldAll, leaveProject, LOOSE, moveProject, placeProject, useEntered, newChatHere, newChatIn, refreshProjects, renameProject, sortProjects, toggleProject, unfoldAll, useFoldedProjects,
  useHostProjects, type ProjectId,
} from "@/state/projects";
import { navigate, currentRoute, useRoute } from "@/state/route";
import { api, errorText, patchLocalConversation, toast, useStore } from "@/state/store";
import { parseProject } from "@/workspace/projects/model";
import { projects as hostProjects } from "@/workspace/projects/api";
import { project as projectApi } from "@/workspace/api";
import { SectionRing } from "./SectionRing";
import { ProjectGitItems, ProjectLanes } from "./ProjectLanes";
import { isLane } from "@/state/lanes";
import { MergeDialog } from "@/workspace/git/MergeDialog";
import { ConfirmDialog, cx, IconButton, Menu, MenuItem, MenuLabel, menuContent, menuItem, MenuSeparator, NameDialog, Tip } from "@/kit";

/** What a chat's row carries when dragged onto a project. */
export const CHAT_DRAG = "application/x-earendel-chat";
/** What a project's row carries when dragged to another place in the list (Hermes' reorderable overview). */
export const PROJECT_DRAG = "application/x-earendel-project";

export type ProjectGroup = { project: ProjectId | null; items: Conversation[] };

/** How many chats a project lists before «Show all (n)» (Hermes' sidebar shows its first few). */
export const FIRST = 3; // Hermes previews three chats per project (projects/model.ts)

/** Projects whose every chat is listed after «Show all (n)», while the app runs. */
const useExpanded = create<{ open: Record<string, true> }>(() => ({ open: {} }));
const setExpanded = (key: string, on: boolean) =>
  useExpanded.setState(({ open }) => {
    const next = { ...open };
    if (on) next[key] = true;
    else delete next[key];
    return { open: next };
  });

/**
 * The Projects section (Giuseppe, 2026-12-10, as Claude desktop's): one row per project with its first chats
 * beneath; the chats with no project are their own section below (ChatsSection). The project of the chat on screen
 * is marked. `label` names a project; `renderRows` draws a section's chats.
 */
export function ProjectList({ groups, label, renderRows, band }: { groups: ProjectGroup[]; label: (id: ProjectId) => string; renderRows: (items: Conversation[]) => React.ReactNode; band: (at: number) => string }) {
  const t = useT();
  const folded = useFoldedProjects();
  const showAll = usePref("EarendelProjectsShowAll");
  const expanded = useExpanded((s) => s.open);
  const route = useRoute();
  const draft = useDraftChoice((s) => s.project);
  const shown = groups.flatMap((g) => (g.project ? [g.project] : []));
  // Collapse all from a project's menu folds the Chats section too, as when «Chat» was a row here.
  const keys = [LOOSE, ...shown];
  const entered = useEntered((s) => s.id);
  const inside = entered ? groups.find((g) => (g.project ?? LOOSE) === entered) : undefined;
  if (inside) return <Entered group={inside} name={inside.project ? label(inside.project) : t("Chat")} renderRows={renderRows} band={band} />;
  return (
    <div className="flex flex-col gap-0.5">
      {groups.map((g) => {
        const key = g.project ?? LOOSE;
        const open = !folded.includes(key);
        // The chat on screen, else the new chat's chosen project, marks its section.
        const here = route ? g.items.some((c) => c.id === route) : !!g.project && draft === g.project;
        // The project's own chats; those working in one of its worktree lanes are listed under the lane (ProjectLanes).
        const own = g.project ? g.items.filter((c) => !isLane(chatProject(c))) : g.items;
        const all = showAll || !!expanded[key] || own.length <= FIRST;
        // The chat on screen always shows, even past the first few.
        const first = all ? own : own.filter((c, i) => i < FIRST || c.id === route);
        const name = g.project ? label(g.project) : t("Chat");
        return (
          <div key={key} data-project={key}>
            <ProjectRow group={g} name={name} open={open} here={here} shown={shown} keys={keys} label={label} />
            {open && own.length > 0 && (
              <div className="mt-0.5 ml-[13px] border-l border-line pl-1.5">
                {renderRows(first)}
                {own.length > FIRST && !showAll && (
                  <button type="button" onClick={() => setExpanded(key, !expanded[key])} className="mt-0.5 flex w-full items-center rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12.5px] text-muted hover:bg-raised hover:text-ink">
                    {expanded[key] ? t("Show fewer") : t("Show all {n} chats", { n: own.length })}
                  </button>
                )}
              </div>
            )}
            {open && g.project && (
              <div className="mt-0.5 ml-[13px] border-l border-line pl-1.5 empty:hidden">
                <ProjectLanes project={g.project} items={g.items} renderRows={renderRows} />
              </div>
            )}
            {open && !g.items.length && (
              <div className="ml-[13px] border-l border-line pl-1.5">
                <button type="button" onClick={() => newChatIn(g.project)} className="flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12.5px] text-muted hover:bg-raised hover:text-ink">
                  <SquarePen size={13} className="shrink-0" />
                  {g.project ? t("New chat in this project") : t("New chat with no project")}
                </button>
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

// As Hermes' Grouping and Ordering submenus: each choice with its icon (Updated a clock, Project a root folder, Status
// a pulse; Created a plus). Hermes' «Gateway & profile» has no counterpart here.
const GROUPINGS: [ListView["grouping"], string, React.ReactNode][] = [
  ["date", "Updated", <Clock key="d" size={14} />],
  ["project", "Project", <FolderRoot key="p" size={14} />],
  ["status", "Status", <Activity key="s" size={14} />],
];
const ORDERS: [ListView["order"], string, React.ReactNode][] = [
  ["recent", "Last activity", <Clock key="r" size={14} />],
  ["created", "Created", <Plus key="c" size={14} />],
  ["title", "Title", <ArrowDownAZ key="t" size={14} />],
];
const STATES: [ListView["state"], string, React.ReactNode?][] = [["all", "All"], ["working", "Working"], ["unread", "Unread"], ["attention", "Needs you"], ["quiet", "Finished"]];

/**
 * The list's header (Hermes' «SESSIONS» row, 2026-12-10): «Chats», the one menu that arranges the whole list
 * (grouping, order, status, archived, show all, reset, collapse, mark read) and «+» to add a project folder.
 * `onCollapse`/`onExpand` fold every section the list shows.
 */
/** The entered project as the header shows it (Hermes: its name, its menu, «Show projects»). */
export type Scope = { key: string; name: string; full?: string; group: ProjectGroup; shown: ProjectId[]; keys: string[]; label: (id: ProjectId) => string };

type Fold = { folded?: boolean; onFold?: () => void; count?: number };

/**
 * The list section's header, as 0.5's section headers (WorkspaceViews.swift SectionHeaderView; Giuseppe, 2026-12-10:
 * «abbiamo perso la UI con il loghino»): the ring, the label in small capitals in the accent, the rule; a chevron
 * when it folds. Inside a project it names the project and does not fold, as Hermes' header there.
 */
function SectionHead({ label, title, folded, onFold, count, children }: Fold & { label: string; title?: string; children?: React.ReactNode }) {
  // The label is never cut while it is a section's own short word (Giuseppe, 2026-12-10: «PROJE…»); only a
  // project's name inside the project may end in an ellipsis. The buttons sit over the rule and show on hover,
  // on keyboard focus and while their menu is open, as Hermes' header: they take no room from the label.
  const inner = (
    <>
      <SectionRing />
      <span title={title} className={`${title ? "min-w-0 truncate" : "shrink-0"} text-[10px] font-semibold tracking-[0.08em] text-accent uppercase`}>{label}</span>
      {onFold && (folded ? <ChevronRight size={11} strokeWidth={2.5} className="shrink-0 text-faint" /> : <ChevronDown size={11} strokeWidth={2.5} className="shrink-0 text-faint" />)}
      {onFold && folded && !!count && <span className="text-[10px] font-semibold tracking-[0.08em] text-faint">{count}</span>}
      <span data-section-rule aria-hidden className="ml-0.5 h-px min-w-0 flex-1 bg-edge" />
    </>
  );
  return (
    <div className="group/head relative mt-1.5 flex h-7 items-center first:mt-0.5">
      {onFold ? (
        <button type="button" aria-expanded={!folded} onClick={onFold} className="flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-2 text-left">
          {inner}
        </button>
      ) : (
        <div className="flex h-7 min-w-0 flex-1 items-center gap-1.5 px-2">{inner}</div>
      )}
      {children && (
        <div
          data-section-actions
          className="absolute top-0 right-1 flex h-7 items-center bg-panel pl-1 opacity-0 transition-opacity group-hover/head:opacity-100 focus-within:opacity-100 has-[[data-state=open]]:opacity-100 [&_button]:h-5 [&_button]:w-5"
        >
          {children}
        </div>
      )}
    </div>
  );
}

export function ListHeader({ onCollapse, onExpand, scope, ...fold }: Fold & { onCollapse: () => void; onExpand: () => void; scope?: Scope }) {
  const t = useT();
  if (scope) {
    const { project, items } = scope.group;
    return (
      <SectionHead label={scope.name} title={scope.full ?? scope.name}>
        <MarkAllRead />
        {project && (
          <ProjectActions project={project} items={items} name={scope.name} shown={scope.shown} keys={scope.keys} label={scope.label}>
            <IconButton label={t("Project actions")} className="h-6 w-6">
              <MoreHorizontal size={14} />
            </IconButton>
          </ProjectActions>
        )}
        <IconButton label={t("Show projects")} onClick={leaveProject} className="h-6 w-6 opacity-70 hover:opacity-100">
          <List size={14} />
        </IconButton>
      </SectionHead>
    );
  }
  return <ListHeaderAll onCollapse={onCollapse} onExpand={onExpand} {...fold} />;
}

function ListHeaderAll({ onCollapse, onExpand, ...fold }: Fold & { onCollapse: () => void; onExpand: () => void }) {
  const t = useT();
  const view = useListView();
  const showAll = usePref("EarendelProjectsShowAll");
  const unread = useUnread();
  const sub = <K extends "grouping" | "order" | "state">(key: K, name: string, choices: [ListView[K], string, React.ReactNode?][], icon: React.ReactNode) => (
    <DropdownMenu.Sub>
      <DropdownMenu.SubTrigger className={menuItem}>
        {icon}
        {t(name)}
        <span className="ml-auto pl-4 text-[12px] text-faint">{t(choices.find(([v]) => v === view[key])?.[1] ?? "")}</span>
        <ChevronRight size={13} />
      </DropdownMenu.SubTrigger>
      <DropdownMenu.Portal>
        <DropdownMenu.SubContent className={menuContent} collisionPadding={8}>
          <DropdownMenu.RadioGroup value={view[key]} onValueChange={(v) => setListView({ [key]: v } as Partial<ListView>)}>
            {choices.map(([value, label, mark]) => (
              <DropdownMenu.RadioItem key={value} value={value} className={menuItem}>
                {mark && <span className="text-muted">{mark}</span>}
                {t(label)}
                <span className="ml-auto w-3.5 pl-4">
                  <DropdownMenu.ItemIndicator>
                    <Check size={14} />
                  </DropdownMenu.ItemIndicator>
                </span>
              </DropdownMenu.RadioItem>
            ))}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.SubContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Sub>
  );
  const check = (checked: boolean, onChange: (v: boolean) => void, text: string) => (
    <DropdownMenu.CheckboxItem checked={checked} onCheckedChange={(v) => onChange(v === true)} className={menuItem}>
      <span className="w-3.5">
        <DropdownMenu.ItemIndicator>
          <Check size={14} />
        </DropdownMenu.ItemIndicator>
      </span>
      {text}
    </DropdownMenu.CheckboxItem>
  );
  const markAllRead = () => readAll(unread);
  return (
    // By project the list holds projects (the chats with no project are their own section), by date or status it
    // holds chats: the header says which.
    <SectionHead label={view.grouping === "project" ? t("Projects") : t("Chats")} {...fold}>
      {/* As Hermes' header: mark all read (only with unread chats), the new project and new chat buttons, the menu. */}
      <MarkAllRead />
      {/* «+» is a new chat, as everywhere else; adding a project has its own folder icon (Giuseppe, 2026-12-10). */}
      <IconButton label={t("Add project (existing folder)")} onClick={() => void addFolder(t)} className="h-6 w-6">
        <FolderPlus size={14} />
      </IconButton>
      <IconButton label={t("Start a new chat")} onClick={newChatHere} className="h-6 w-6">
        <Plus size={14} />
      </IconButton>
      {/* As Hermes: it opens from the button towards the chat, never over the list (Giuseppe, 2026-12-10). */}
      <Menu
        label={t("Arrange the list")}
        align="start"
        trigger={
          <IconButton label={t("Arrange the list")} className="h-6 w-6">
            <ListFilter size={14} className={isCustom(view) || showAll ? "text-accent" : undefined} />
          </IconButton>
        }
      >
        <MenuItem onSelect={() => void addFolder(t)}>
          <FolderPlus size={14} />
          {t("Add project…")}
        </MenuItem>
        <MenuSeparator />
        {sub("grouping", "Group", GROUPINGS, <Layers size={14} />)}
        {sub("order", "Order", ORDERS, <ArrowDownAZ size={14} />)}
        {view.grouping === "project" && check(showAll, (v) => setPref("EarendelProjectsShowAll", v), t("All chats"))}
        <MenuSeparator />
        <MenuLabel>{t("Filters")}</MenuLabel>
        {sub("state", "Status", STATES, <ListFilter size={14} />)}
        {check(view.archived, (v) => setListView({ archived: v }), t("Archived"))}
        <MenuItem disabled={!isCustom(view) && !showAll} onSelect={() => {
          setListView(DEFAULT_VIEW);
          setPref("EarendelProjectsShowAll", false);
        }}>
          <RotateCcw size={14} />
          {t("Reset")}
        </MenuItem>
        <MenuSeparator />
        <MenuItem onSelect={onCollapse}>
          <ChevronsDownUp size={14} />
          {t("Collapse all")}
        </MenuItem>
        <MenuItem onSelect={onExpand}>
          <ChevronsUpDown size={14} />
          {t("Expand all")}
        </MenuItem>
        <MenuItem disabled={!unread.length} onSelect={markAllRead}>
          <CheckCheck size={14} />
          {t("Mark as read")}
        </MenuItem>
      </Menu>
    </SectionHead>
  );
}

/** The chats not archived that wait to be read. */
function useUnread() {
  const chats = useStore((s) => s.app.conversations);
  return Object.values(chats).filter((c) => !c.archived && !isTemporary(c) && isUnread(c));
}

function readAll(chats: Conversation[]) {
  const at = Date.now();
  for (const c of chats) {
    patchLocalConversation(c.id, { last_read_at: at });
    api().patchConversation(c.id, { last_read_at: at }).catch(() => {});
  }
}

/** Hermes' «Mark all as read» button: in the header only while some chat is unread. */
function MarkAllRead() {
  const t = useT();
  const unread = useUnread();
  if (!unread.length) return null;
  return (
    <IconButton label={t("Mark all as read")} onClick={() => readAll(unread)} className="h-6 w-6">
      <CheckCheck size={14} />
    </IconButton>
  );
}

/** How many chats an entered project lists at first, then 50 more each time (Hermes' lanes, projects/model.ts). */
const LANE_FIRST = 5;
const LANE_STEP = 50;

/**
 * An entered project, as Hermes lists it inside: «All projects» to go back, then its chats under date dividers, the
 * first five, then «Show n more in …» fifty at a time.
 */
function Entered({ group, name, renderRows, band }: { group: ProjectGroup; name: string; renderRows: (items: Conversation[]) => React.ReactNode; band: (at: number) => string }) {
  const t = useT();
  const route = useRoute();
  const [limit, setLimit] = useState(LANE_FIRST);
  // The project's own chats by date; those in its worktree lanes under each lane, after them.
  const items = group.project ? group.items.filter((c) => !isLane(chatProject(c))) : group.items;
  // The chat on screen always shows, even past the limit.
  const first = items.filter((c, i) => i < limit || c.id === route);
  const days: { band: string; items: Conversation[] }[] = [];
  for (const c of first) {
    const b = band(c.updated_at);
    const last = days.at(-1);
    if (last && last.band === b) last.items.push(c);
    else days.push({ band: b, items: [c] });
  }
  const more = items.length - first.length;
  return (
    <div className="flex flex-col gap-0.5">
      <button type="button" onClick={leaveProject} className="group/back flex w-full items-center gap-1.5 rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12px] text-faint">
        <ArrowLeft size={13} className="shrink-0 opacity-60 group-hover/back:opacity-100" />
        <span className="opacity-80 group-hover/back:text-ink group-hover/back:underline group-hover/back:opacity-100">{t("All projects")}</span>
      </button>
      {days.map((d, i) => (
        <div key={`${d.band}:${i}`}>
          <div className="px-2 pt-1.5 pb-0.5 text-[11px] text-faint">{d.band}</div>
          {renderRows(d.items)}
        </div>
      ))}
      {!group.items.length && <p className="px-2 py-1 text-[12.5px] text-faint">{t("No chats yet")}</p>}
      {more > 0 && (
        <button type="button" onClick={() => setLimit((n) => n + LANE_STEP)} className="flex w-full items-center rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12.5px] text-muted hover:bg-raised hover:text-ink">
          {t("Show {n} more in {name}", { n: Math.min(more, LANE_STEP), name })}
        </button>
      )}
      {group.project && <ProjectLanes project={group.project} items={group.items} renderRows={renderRows} />}
    </div>
  );
}

/**
 * The chats with no project, as their own section below the projects (Giuseppe, 2026-12-10: as Claude desktop's,
 * «Chat» among the projects read like a project): 0.5's header, folded on its own (kept as «Chat»'s row was), then
 * «New chat with no project», then the chats, the first few and «Show all n chats» as a project's. A project's chat
 * dropped on it leaves its project, with Undo.
 */
export function ChatsSection({ group, renderRows }: { group: ProjectGroup; renderRows: (items: Conversation[]) => React.ReactNode }) {
  const t = useT();
  const folded = useFoldedProjects().includes(LOOSE);
  const showAll = usePref("EarendelProjectsShowAll");
  const expanded = useExpanded((s) => !!s.open[LOOSE]);
  const route = useRoute();
  const all = useStore((s) => s.app.conversations);
  const [over, setOver] = useState(false);
  const { items } = group;
  const every = showAll || expanded || items.length <= FIRST;
  // The chat on screen always shows, even past the first few.
  const first = every ? items : items.filter((c, i) => i < FIRST || c.id === route);
  const name = t("Chats");
  const take = (e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes(CHAT_DRAG)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    setOver(true);
  };
  const drop = (e: React.DragEvent) => {
    setOver(false);
    const id = e.dataTransfer.getData(CHAT_DRAG);
    const c = id ? all[id] : undefined;
    if (!c) return;
    e.preventDefault();
    moveChat(c, null, moved(t, c, name));
  };
  return (
    <div
      data-section="chats"
      data-over={over || undefined}
      onDragOver={take}
      onDragEnter={take}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(false);
      }}
      onDrop={drop}
      className={cx("rounded-lg border", over ? "border-accent bg-accent-soft" : "border-transparent")}
    >
      <SectionHead label={name} folded={folded} onFold={() => toggleProject(LOOSE)} count={items.length} />
      {!folded && (
        <>
          <button type="button" onClick={() => newChatIn(null)} className="flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12.5px] text-muted hover:bg-raised hover:text-ink">
            <SquarePen size={13} className="shrink-0" />
            {t("New chat with no project")}
          </button>
          {items.length > 0 ? renderRows(first) : <p className="px-2 py-1 text-[12px] text-faint">{t("Chats with no project go here.")}</p>}
          {items.length > FIRST && !showAll && (
            <button type="button" onClick={() => setExpanded(LOOSE, !expanded)} className="mt-0.5 flex w-full items-center rounded-lg px-2 py-(--row-y) leading-[18px] text-left text-[12.5px] text-muted hover:bg-raised hover:text-ink">
              {expanded ? t("Show fewer") : t("Show all {n} chats", { n: items.length })}
            </button>
          )}
        </>
      )}
    </div>
  );
}

/** Adds a folder of this Mac as a project: the same working copy as Projects › «Import folder…». */
async function addFolder(t: (s: string, v?: Record<string, string | number>) => string) {
  const native = shell();
  if (!native) return toast(t("Adding a folder needs the Earendel app."));
  const start = useStore.getState().settings?.person.projects_folder ?? undefined;
  const [folder] = await native.pickFiles({ directory: true, title: t("Add project (existing folder)"), start });
  if (!folder) return;
  toast(t("Creating the working copy…"));
  try {
    const reply = await hostProjects.importFolder(folder);
    const p = parseProject(reply);
    if (!p) return toast(t("The folder was not added."));
    await refreshProjects();
    // A git repository is worked on in place, on a branch of Earendel's own (1.61.0: developer_sessions
    // `adopt_repository`); any other folder's text files are copied into Earendel's Projects folder.
    const git = (reply as { git?: { branch?: unknown } } | null)?.git;
    if (git && typeof git.branch === "string")
      toast(t("Project added: {name}. Arc works in your repository on its own branch {branch}; your branches and your uncommitted changes stay as they are.", { name: p.name, branch: git.branch }));
    else toast(t("Project added: {name}. Arc works on a copy of its text files in Earendel's folder; your folder stays as it is.", { name: p.name }));
  } catch (e) {
    toast(errorText(e));
  }
}

/**
 * An archive change that keeps the chat's old folder: the host clears `folder_id` on any change of `archived` unless
 * the same change names it (service.rs), and folders' data must not be lost (2026-12-10).
 */
export const archivePatch = (c: Conversation, on: boolean) => ({ archived: on, ...(c.folder_id ? { folder_id: c.folder_id } : {}) });

/** The toast after a move: where the chat went, with Undo. */
export const moved = (t: (s: string, v?: Record<string, string | number>) => string, c: Conversation, to: string) => ({
  text: t("“{title}” moved to “{name}”.", { title: c.title || t("New chat"), name: to }),
  undo: t("Undo"),
});

/** Moves a chat to `project` (null: no project, the Chats section): shown at once, put back with the host's reason if it refuses. */
export function moveChat(c: Conversation, project: ProjectId | null, said?: { text: string; undo: string }) {
  const before = c.project?.trim() || null;
  if (before === project) return;
  choose(c, { project });
  if (said) toast(said.text, { label: said.undo, run: () => choose({ ...c, project }, { project: before }) });
}

function ProjectRow({ group, name, open, here, shown, keys, label }: { group: ProjectGroup; name: string; open: boolean; here: boolean; shown: ProjectId[]; keys: string[]; label: (id: ProjectId) => string }) {
  const t = useT();
  const { project, items } = group;
  const key = project ?? LOOSE;
  const [menu, setMenu] = useState(false);
  const [over, setOver] = useState(false);
  // As Hermes: a project is dragged to a new place when there are two or more.
  const draggable = !!project && shown.length > 1;
  // A project dragged over this row lands before («before») or after it, as the line shows.
  const [slot, setSlot] = useState<"before" | "after" | null>(null);
  const all = useStore((s) => s.app.conversations);
  const request = useHostProjects((s) => (project ? s.requests?.[project] : undefined));
  const take = (e: React.DragEvent) => {
    if (e.dataTransfer.types.includes(PROJECT_DRAG)) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      const box = e.currentTarget.getBoundingClientRect();
      setSlot(e.clientY > box.top + box.height / 2 ? "after" : "before");
      return;
    }
    if (!e.dataTransfer.types.includes(CHAT_DRAG)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    setOver(true);
  };
  const drop = (e: React.DragEvent) => {
    setOver(false);
    const moving = e.dataTransfer.getData(PROJECT_DRAG);
    if (moving && project) {
      e.preventDefault();
      placeProject(shown, moving, project, slot === "after");
      setSlot(null);
      return;
    }
    setSlot(null);
    const id = e.dataTransfer.getData(CHAT_DRAG);
    const c = id ? all[id] : undefined;
    if (!c) return;
    e.preventDefault();
    moveChat(c, project, moved(t, c, name));
  };
  return (
    <div
      // As Hermes: «Chat» (its Home) is a bucket, not a project: no menu, and a chat is never dropped back into it.
      onContextMenu={(e) => {
        if (!project) return;
        e.preventDefault();
        setMenu(true);
      }}
      onDragOver={project ? take : undefined}
      onDragEnter={project ? take : undefined}
      onDragLeave={() => {
        setOver(false);
        setSlot(null);
      }}
      onDrop={project ? drop : undefined}
      // As Hermes: a project row is dragged to a new place.
      draggable={draggable}
      onDragStart={(e) => {
        if (!project) return;
        e.dataTransfer.setData(PROJECT_DRAG, project);
        e.dataTransfer.effectAllowed = "move";
      }}
      onDragEnd={() => setSlot(null)}
      data-project-row={key}
      data-here={here || undefined}
      className={cx(
        "group/row relative flex items-center rounded-lg border select-none",
        over ? "border-accent bg-accent-soft" : here && !open ? "border-transparent bg-raised" : "border-transparent hover:bg-raised",
        slot === "before" && "before:absolute before:inset-x-1 before:-top-[2px] before:h-[2px] before:rounded-full before:bg-accent",
        slot === "after" && "after:absolute after:inset-x-1 after:-bottom-[2px] after:h-[2px] after:rounded-full after:bg-accent",
      )}
    >
      {/* As Hermes: the name enters the project (only its chats listed); the rest of the row shows or hides its
          chats, with a chevron on hover, when it has any. No count. */}
      <button type="button" onClick={() => enterProject(key)} title={request ? `${t("Open “{name}”", { name })}\n${request}` : t("Open “{name}”", { name })} className="flex min-w-0 shrink items-center gap-1.5 py-(--row-y) leading-[18px] pr-1 pl-2 text-left text-[13px]">
        {/* The project of the chat on screen: its icon in the accent, as the composer's chip and the header name it.
            A row that can be dragged shows a grip in its place on hover, as Hermes' handle. */}
        <span className="relative inline-flex shrink-0">
          {project ? (open && items.length ? <FolderOpen size={15} className={cx(here ? "text-accent" : "text-muted", draggable && "group-hover/row:invisible")} /> : <FolderIcon size={15} className={cx(here ? "text-accent" : "text-muted", draggable && "group-hover/row:invisible")} />) : <MessageSquare size={15} className={here ? "text-accent" : "text-muted"} />}
          {draggable && <GripVertical size={15} aria-hidden className="invisible absolute inset-0 cursor-grab text-faint group-hover/row:visible" />}
        </span>
        <span className="truncate font-medium text-ink">{name}</span>
      </button>
      {items.length > 0 ? (
        <Tip text={open ? t("Hide the chats of “{name}”", { name }) : t("Show the chats of “{name}”", { name })}>
          <button
            type="button"
            aria-expanded={open}
            aria-label={open ? t("Hide the chats of “{name}”", { name }) : t("Show the chats of “{name}”", { name })}
            onClick={() => toggleProject(key)}
            className="flex min-w-6 flex-1 items-center self-stretch text-faint"
          >
            <ChevronRight size={13} className={cx("shrink-0 opacity-0 transition-transform duration-150 group-hover/row:opacity-100", open && "rotate-90")} />
          </button>
        </Tip>
      ) : (
        <span className="flex-1" />
      )}
      {project && (
        <ProjectActions project={project} items={items} name={name} shown={shown} keys={keys} label={label} open={menu} onOpenChange={setMenu} tip={t("Project actions")}>
          <button type="button" aria-label={t("Project actions")} className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded text-faint opacity-0 group-hover/row:opacity-100 hover:text-ink focus:opacity-100 data-[state=open]:opacity-100">
            <MoreHorizontal size={15} />
          </button>
        </ProjectActions>
      )}
      {/* As Hermes: the new chat «+» sits outermost, after the ⋯ menu. */}
      <IconButton label={project ? t("New chat in “{name}”", { name }) : t("New chat with no project")} onClick={() => newChatIn(project)} className="mr-1 h-6 w-6 opacity-0 group-hover/row:opacity-100 focus:opacity-100">
        <Plus size={14} />
      </IconButton>
    </div>
  );
}

/**
 * A project's menu (Claude desktop's, Giuseppe 2026-12-10) and its rename and delete dialogs: on the project's row
 * (⋯ and right-click) and in the list's header while the project is entered. `children` is the ⋯ button.
 */
export function ProjectActions({
  project, items, name, shown, keys, label, open, onOpenChange, children, tip,
}: {
  project: ProjectId; items: Conversation[]; name: string; shown: ProjectId[]; keys: string[]; label: (id: ProjectId) => string;
  open?: boolean; onOpenChange?: (on: boolean) => void; children: React.ReactNode;
  /** A tip for a plain ⋯ button (an IconButton has its own); around the trigger, as Tip passes no props on. */
  tip?: string;
}) {
  const t = useT();
  const dir = useHostProjects((s) => s.dirs[project]);
  const view = useListView();
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [merging, setMerging] = useState<{ branch: string | null; target: string | null } | null>(null);
  const at = shown.indexOf(project);
  const saved = items.filter((c) => !isTemporary(c));
  const archived = (chats: Conversation[], on: boolean) => {
    for (const c of chats) {
      patchLocalConversation(c.id, { archived: on });
      api().patchConversation(c.id, archivePatch(c, on)).catch((e) => toast(errorText(e)));
    }
  };
  const archiveAll = () => {
    archived(saved, true);
    toast(saved.length === 1 ? t("1 chat archived.") : t("{n} chats archived.", { n: saved.length }), { label: t("Undo"), run: () => archived(saved, false) });
  };
  const deleteAll = async () => {
    const shownChat = currentRoute();
    const failed: string[] = [];
    for (const c of items) {
      try {
        await api().deleteConversation(c.id);
        if (isTemporary(c)) forgetTemporary(c.id);
        useStore.setState((s) => {
          const { [c.id]: _gone, ...conversations } = s.app.conversations;
          return { app: { ...s.app, conversations } };
        });
        if (shownChat === c.id) navigate(null);
      } catch (e) {
        failed.push(errorText(e));
      }
    }
    if (failed.length) toast(failed[0]!);
  };
  // The folder: from the jobs read, else the host's answer for one of the project's chats.
  const reveal = async () => {
    const where = dir ?? (items[0] ? await projectApi.info(items[0].id).then((i) => i.dir ?? undefined, () => undefined) : undefined);
    if (!where) return toast(t("The Finder cannot show it: it is no longer there."));
    void shell()?.revealInFinder(where).catch(() => toast(t("The Finder cannot show it: it is no longer there.")));
  };
  return (
    <>
      <DropdownMenu.Root open={open} onOpenChange={onOpenChange}>
        {tip ? (
          <Tip text={tip}>
            <DropdownMenu.Trigger asChild>{children}</DropdownMenu.Trigger>
          </Tip>
        ) : (
          <DropdownMenu.Trigger asChild>{children}</DropdownMenu.Trigger>
        )}
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="start" className={cx(menuContent, "min-w-56")}>
            <MenuItem onSelect={() => newChatIn(project)}>
              <SquarePen size={14} />
              {t("New chat")}
            </MenuItem>
            <ProjectGitItems project={project} onMerge={setMerging} />
            <MenuSeparator />
            <MenuItem disabled={at <= 0} onSelect={() => moveProject(shown, project, -1)}>
              <ArrowUp size={14} />
              {t("Move up")}
            </MenuItem>
            <MenuItem disabled={at < 0 || at >= shown.length - 1} onSelect={() => moveProject(shown, project, 1)}>
              <ArrowDown size={14} />
              {t("Move down")}
            </MenuItem>
            <MenuItem disabled={shown.length < 2} onSelect={() => sortProjects(shown, label)}>
              <ArrowDownAZ size={14} />
              {t("Sort A to Z")}
            </MenuItem>
            <MenuSeparator />
            <GroupBy view={view} />
            <MenuItem onSelect={() => foldAll(keys)}>
              <ChevronsDownUp size={14} />
              {t("Collapse all")}
            </MenuItem>
            <MenuItem onSelect={unfoldAll}>
              <ChevronsUpDown size={14} />
              {t("Expand all")}
            </MenuItem>
            <MenuSeparator />
            <MenuItem onSelect={() => setRenaming(true)}>
              <Pencil size={14} />
              {t("Rename…")}
            </MenuItem>
            <MenuItem disabled={(!dir && !items.length) || !shell()} onSelect={() => void reveal()}>
              <FolderSearch size={14} />
              {t("Show in Finder")}
            </MenuItem>
            <MenuSeparator />
            <MenuItem disabled={!saved.length} onSelect={archiveAll}>
              <Archive size={14} />
              {t("Archive all ({n})", { n: saved.length })}
            </MenuItem>
            <MenuItem danger disabled={!items.length} onSelect={() => setDeleting(true)}>
              <Trash2 size={14} />
              {t("Delete all chats ({n})", { n: items.length })}
            </MenuItem>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
      {merging && <MergeDialog project={project} branch={merging.branch} target={merging.target} onClose={() => setMerging(null)} />}
      {renaming && (
        <NameDialog
          title={t("Rename project")}
          initial={name}
          onSubmit={(v) => {
            const before = pref("EarendelProjectNames")[project] ?? "";
            if (!renameProject(project, v)) return toast(t("The name was not saved."));
            toast(t("Renamed “{name}”.", { name: v.trim() }), { label: t("Undo"), run: () => renameProject(project, before) });
          }}
          onClose={() => setRenaming(false)}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={items.length === 1 ? t("Delete 1 chat of “{name}”?", { name }) : t("Delete {n} chats of “{name}”?", { n: items.length, name })}
          text={t("The chats and their attached files are deleted. The project's folder and its files on this Mac stay as they are.")}
          action={items.length === 1 ? t("Delete 1 chat") : t("Delete {n} chats", { n: items.length })}
          danger
          onConfirm={deleteAll}
          onClose={() => setDeleting(false)}
        />
      )}
    </>
  );
}

/** Group › Updated / Project / Status: the list's grouping, as the list's own menu sets it. */
function GroupBy({ view }: { view: ListView }) {
  const t = useT();
  return (
    <DropdownMenu.Sub>
      <DropdownMenu.SubTrigger className={menuItem}>
        <Layers size={14} />
        {t("Group")}
        <span className="ml-auto pl-4 text-[12px] text-faint">{t(GROUPINGS.find(([g]) => g === view.grouping)?.[1] ?? "")}</span>
        <ChevronRight size={13} />
      </DropdownMenu.SubTrigger>
      <DropdownMenu.Portal>
        <DropdownMenu.SubContent className={menuContent} collisionPadding={8}>
          <DropdownMenu.RadioGroup value={view.grouping} onValueChange={(v) => setListView({ grouping: v as ListView["grouping"] })}>
            {GROUPINGS.map(([g, label, mark]) => (
              <DropdownMenu.RadioItem key={g} value={g} className={menuItem}>
                <span className="text-muted">{mark}</span>
                {t(label)}
                <span className="ml-auto w-3.5 pl-4">
                  <DropdownMenu.ItemIndicator>
                    <Check size={14} />
                  </DropdownMenu.ItemIndicator>
                </span>
              </DropdownMenu.RadioItem>
            ))}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.SubContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Sub>
  );
}

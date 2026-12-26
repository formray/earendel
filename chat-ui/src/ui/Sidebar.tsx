import { useState } from "react";
import { create } from "zustand";
import { DropdownMenu } from "radix-ui";
import { Archive, ArchiveRestore, Check, ChevronDown, ChevronRight, CircleStop, Download, Folder as FolderIcon, MoreHorizontal, PanelLeftClose, Pencil, Pin, PinOff, Search, Settings as SettingsIcon, SquarePen, Trash2 } from "lucide-react";
import type { Conversation } from "@/contract";
import { shell } from "@/frame/shell";
import { HelpRow, PlaceRows } from "@/pages/PlaceRows";
import { useShortcutTitle } from "@/settings/useShortcutTitle";
import { useLang, useT, type Lang } from "@/i18n/i18n";
import { isRunning, pendingFor } from "@/state/app";
import { arrange, DEFAULT_VIEW, isCustom, useListView, type ChatState } from "@/state/listView";
import { isUnread } from "@/state/read";
import { chatProject, foldAll, LOOSE, newChatHere, useEntered, useEnteredUpkeep, orderProjects, unfoldAll, useHostProjects, useProjectName, useProjectOrder, useProjectsSync } from "@/state/projects";
import { navigate, useRoute } from "@/state/route";
import { api, errorText, patchLocalConversation, toast, useStore } from "@/state/store";
import { useViewMode } from "@/state/viewMode";
import { PREFS, setPref, usePref } from "@/settings/prefs";
import { dragRegion } from "@/frame/TopBar";
import { ConfirmDialog, cx, IconButton, MenuLabel, menuContent, menuItem, MenuItem, MenuSeparator, Spinner, Tip } from "@/kit";
import { archivePatch, CHAT_DRAG, ChatsSection, ListHeader, moved, moveChat, ProjectList } from "./ProjectList";
import { sectionOf } from "@/state/lanes";
import { LEVEL_NAME, LEVELS, setChatLevel, useLevel, type Level } from "./appearance";
import { forgetTemporary, isTemporary } from "@/state/temporary";
import { relativeAge, useRowClock } from "@/state/age";
import { ImportNotice } from "./ImportNotice";
import { saveExport } from "./exportChat";
import { SectionRing } from "./SectionRing";


/** A status band's name: the Status filter's words. */
const STATE_BAND: Record<ChatState, string> = { attention: "Needs you", working: "Working", unread: "Unread", quiet: "Finished" };

/** The by-day band of a time: Today, Yesterday, Previous 7 / 30 days, then the month. */
function dayBand(at: number, lang: Lang, t: (s: string) => string) {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const today = start.getTime();
  const day = 86400000;
  if (at >= today) return t("Today");
  if (at >= today - day) return t("Yesterday");
  if (at >= today - 7 * day) return t("Previous 7 days");
  if (at >= today - 30 * day) return t("Previous 30 days");
  return new Intl.DateTimeFormat(lang === "it" ? "it-IT" : "en-GB", { month: "long", year: "numeric" }).format(new Date(at));
}

/**
 * The keys beside New chat and Settings (N2.11). In the app they are the person's own, from Settings › Shortcuts
 * (none when turned off); in a plain browser ⌘N belongs to the browser, so the page's own ⇧⌘O and ⌘, show.
 */
function useSidebarKeys() {
  const newKeys = useShortcutTitle("newSession");
  const settingsKeys = useShortcutTitle("settings");
  return shell() ? { newKeys, settingsKeys } : { newKeys: "⇧⌘O", settingsKeys: "⌘," };
}

export function Sidebar({ onSearch, onSettings, onHide }: { onSearch: () => void; onSettings: (page?: string) => void; onHide: () => void }) {
  const t = useT();
  const lang = useLang();
  const { newKeys, settingsKeys } = useSidebarKeys();
  const all = useStore((s) => s.app.conversations);
  const app = useStore((s) => s.app);
  const view = useListView();
  const byProject = view.grouping === "project";
  const stateOf = (c: Conversation): ChatState =>
    pendingFor(app, c.id) > 0 ? "attention" : isRunning(app, c.id) ? "working" : isUnread(c) ? "unread" : "quiet";
  // Projects are the list's sections (2026-12-10): a chat's is the one it names, else its newest job's folder, as the
  // host's runner picks the folder of its next job. Old folders are no longer a section; their data stays stored.
  useProjectsSync();
  const label = useProjectName();
  const owned = useHostProjects((s) => s.owned);
  const requests = useHostProjects((s) => s.requests);
  const saved = useProjectOrder();
  const active = useEntered((s) => s.active);
  // A lane's chats are listed under its project (Hermes: repo → lane → chats); ProjectList splits them by lane.
  const projectOf = (c: Conversation) => {
    const p = chatProject(c);
    return p ? sectionOf(p) : null;
  };
  const { pinned, groups, archived } = arrange(Object.values(all), view, stateOf, (at) => dayBand(at, lang, t), projectOf, {
    known: owned,
    order: (ids, latest) => orderProjects(ids, saved, latest, active, label),
  });
  const anyChat = Object.values(all).some((c) => !c.archived);
  // The entered project (Hermes' project switcher): the header names it while the list shows only its chats.
  const entered = useEntered((s) => s.id);
  const projectGroups = groups.flatMap((g) => (g.kind === "project" ? [{ project: g.project, items: g.items }] : []));
  // The chats with no project are a section of their own below the projects (Giuseppe, 2026-12-10), not entered.
  const loose = projectGroups.find((g) => !g.project);
  const projectsOnly = projectGroups.filter((g) => g.project);
  const inside = byProject && entered ? projectsOnly.find((g) => g.project === entered) : undefined;
  useEnteredUpkeep(inside ? entered : null, byProject);
  const scope = inside
    ? { key: entered!, name: inside.project ? label(inside.project) : t("Chat"), full: inside.project ? requests?.[inside.project] : undefined, group: inside, shown: projectGroups.flatMap((g) => (g.project ? [g.project] : [])), keys: projectGroups.map((g) => g.project ?? LOOSE), label }
    : undefined;
  // Collapse all / Expand all of the list's menu: every section it shows, Pinned and Archived included.
  const collapseAll = () => {
    const days = groups.flatMap((g) => (g.kind === "day" ? [`day:${dayBand(g.at, lang, t)}`] : g.kind === "state" ? [`state:${g.state}`] : []));
    useFolded.setState({ folded: Object.fromEntries(["pinned", "archived", ...days].map((k) => [k, true as const])) });
    foldAll(groups.flatMap((g) => (g.kind === "project" ? [g.project ?? LOOSE] : [])));
  };
  const expandAll = () => {
    resetFolded();
    unfoldAll();
  };
  const listFolded = useFolded((s) => !!s.folded.list);
  const rows = (items: Conversation[]) => (
    <Rows>
      {items.map((c) => (
        <Row key={c.id} c={c} />
      ))}
    </Rows>
  );
  const [width, setWidth] = useSidebarWidth();
  return (
    <nav data-chat-sidebar="" aria-label={t("Chats")} style={{ width }} className="relative flex h-full shrink-0 flex-col border-r border-line bg-panel">
      <WidthHandle width={width} onWidth={setWidth} />
      {/* The three buttons always stay inside the sidebar, down to its 200 px. No brand here: the empty chat shows it
          (founder, 2026-12-07); the space between the traffic lights and the buttons stays a drag region. */}
      <div {...dragRegion} className="flex h-[var(--topbar)] shrink-0 items-center gap-1 pr-2 pl-[calc(var(--traffic-inset)+12px)]">
        <span {...dragRegion} className="min-w-0 flex-1 self-stretch" />
        <div className="ml-auto flex shrink-0 items-center">
          <IconButton label={t("Search chats (⌘K)")} onClick={onSearch}>
            <Search size={16} />
          </IconButton>
          <IconButton label={t("Hide the sidebar")} onClick={onHide}>
            <PanelLeftClose size={16} />
          </IconButton>
        </div>
      </div>
      <div className="px-2 pb-1">
        <button type="button" onClick={newChatHere} className="flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-[13.5px] font-medium hover:bg-raised">
          <SquarePen size={16} className="text-accent" />
          {t("New chat")}
          {newKeys && <span className="ml-auto text-[11px] text-faint">{newKeys}</span>}
        </button>
      </div>
      <PlaceRows />
      <ImportNotice />
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <Section label={t("Pinned")} fold="pinned" count={pinned.length}>
          <Rows>
            {pinned.map((c) => (
              <Row key={c.id} c={c} />
            ))}
          </Rows>
          {!pinned.length && (
            <p className="px-2 py-1 text-[12px] text-faint">
              {view.state !== DEFAULT_VIEW.state ? t("No pinned chat matches the list's filter.") : t("Hold ⇧ and click a chat to pin it, or use the right-click menu.")}
            </p>
          )}
        </Section>
        {/* As Hermes: Pinned first, then the list's own section, whose header holds its buttons (0.5's header). */}
        <ListHeader onCollapse={collapseAll} onExpand={expandAll} scope={scope} folded={listFolded} onFold={() => toggleFolded("list")} count={byProject ? projectsOnly.length : groups.reduce((n, g) => n + g.items.length, 0)} />
        {!listFolded &&
          (byProject ? (
            <>
              <ProjectList groups={projectsOnly} label={label} renderRows={rows} band={(at) => dayBand(at, lang, t)} />
              {/* No project yet (a filter is not the cause): what a project is and how one appears (Giuseppe, 2026-12-10). */}
              {!inside && !projectsOnly.length && view.state === DEFAULT_VIEW.state && (
                <p className="px-2 py-1 text-[12px] text-faint">{t("A project appears when Arc builds something for you, or when you add a folder.")}</p>
              )}
            </>
          ) : (
            groups.map((g) => {
              if (g.kind === "project") return null;
              // By status (Hermes' Group › Status): one band per state, in the Status filter's words.
              const band = g.kind === "day" ? dayBand(g.at, lang, t) : t(STATE_BAND[g.state]);
              const key = g.kind === "day" ? `day:${band}` : `state:${g.state}`;
              return (
                <Section key={key} fold={key} count={g.items.length} label={band}>
                  {rows(g.items)}
                </Section>
              );
            })
          ))}
        {byProject && !inside && loose && <ChatsSection group={loose} renderRows={rows} />}
        {archived.length > 0 && (
          <Section label={t("Archived")} fold="archived" count={archived.length}>
            <Rows>
              {archived.map((c) => (
                <Row key={c.id} c={c} />
              ))}
            </Rows>
          </Section>
        )}
        {/* By project, the two sections say what goes in each. */}
        {!anyChat && !byProject && <p className="px-2 py-3 text-[12.5px] text-faint">{t("Your chats will appear here.")}</p>}
        {anyChat && isCustom(view) && !pinned.length && !groups.some((g) => g.items.length) && !archived.length && (
          <p className="px-2 py-3 text-[12.5px] text-faint">{t("No chat matches the list's filter.")}</p>
        )}
      </div>
      <div className="space-y-px border-t border-line px-2 py-1">
        <button type="button" onClick={() => onSettings("archived")} className="flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-[13px] text-muted hover:bg-raised hover:text-ink">
          <Archive size={15} />
          {t("Archived chats")}
        </button>
        <button type="button" onClick={() => onSettings()} className="flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-[13px] text-muted hover:bg-raised hover:text-ink">
          <SettingsIcon size={15} />
          {t("Settings")}
          {settingsKeys && <span className="ml-auto text-[11px] text-faint">{settingsKeys}</span>}
        </button>
        <HelpRow />
      </div>
    </nav>
  );
}

const WIDTH = { min: 200, max: 420, start: PREFS.EarendelSidebarWidth.standard };
const clampWidth = (w: number) => (Number.isFinite(w) && w > 0 ? Math.min(WIDTH.max, Math.max(WIDTH.min, Math.round(w))) : WIDTH.start);

/**
 * The list's width (N2.9): dragged, kept across launches (page key `EarendelSidebarWidth`, 260 at first as
 * today's PaneWidths), between 200 and 420 px as today. A drag shows each step and keeps only where it ends.
 */
function useSidebarWidth(): [number, (w: number, done?: boolean) => void] {
  const kept = clampWidth(usePref("EarendelSidebarWidth"));
  const [dragging, setDragging] = useState<number | null>(null);
  return [
    dragging ?? kept,
    (w, done = true) => {
      const next = clampWidth(w);
      if (done) {
        setDragging(null);
        setPref("EarendelSidebarWidth", next);
      } else setDragging(next);
    },
  ];
}

/** The list's right edge: drag it, or focus it and use the arrows; a double-click goes back to the start width. */
function WidthHandle({ width, onWidth }: { width: number; onWidth: (w: number, done?: boolean) => void }) {
  const t = useT();
  const drag = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const from = e.clientX - width;
    const move = (m: PointerEvent) => onWidth(m.clientX - from, false);
    const up = (u: PointerEvent) => {
      onWidth(u.clientX - from);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
    };
    document.body.style.cursor = "col-resize";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={t("Width of the chat list")}
      aria-valuemin={WIDTH.min}
      aria-valuemax={WIDTH.max}
      aria-valuenow={width}
      tabIndex={0}
      onPointerDown={drag}
      onDoubleClick={() => onWidth(WIDTH.start)}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          onWidth(width + (e.key === "ArrowRight" ? 16 : -16));
        }
      }}
      className="absolute top-0 -right-[3px] z-10 h-full w-1.5 cursor-col-resize outline-none hover:bg-accent/40 focus-visible:bg-accent/60"
    />
  );
}

/**
 * A list of chat rows with a small gap between them, so the active row's outline and a hovered row's fill never
 * touch (Giuseppe, 2026-12-05: «two rounded shapes stuck together»). 3 px: the outline is drawn 1 px outside the row.
 */
function Rows({ children }: { children: React.ReactNode }) {
  return (
    <div data-chat-rows className="flex flex-col gap-[3px]">
      {children}
    </div>
  );
}

/** Which sections are folded, by their key: while the app runs, as 0.5's (Workspace.swift SessionFilter.collapsed). */
const useFolded = create<{ folded: Record<string, true> }>(() => ({ folded: {} }));
const toggleFolded = (key: string) =>
  useFolded.setState(({ folded }) => {
    const next = { ...folded };
    if (next[key]) delete next[key];
    else next[key] = true;
    return { folded: next };
  });
/** For tests: every section unfolded. */
export const resetFolded = () => useFolded.setState({ folded: {} });

/**
 * A section of the list as 0.5 draws it (WorkspaceViews.swift SectionHeaderView; Giuseppe, 2026-12-05): a ring, the
 * label in small capitals, a rule to the edge, a chevron; a click folds it, and folded it says how many it holds.
 */
function Section({ label, fold, count, action, children }: { label: string; fold: string; count: number; action?: React.ReactNode; children: React.ReactNode }) {
  const folded = useFolded((s) => !!s.folded[fold]);
  return (
    <div className="mt-1.5 first:mt-0.5">
      <div className="flex h-7 items-center gap-1">
        <button
          type="button"
          aria-expanded={!folded}
          onClick={() => toggleFolded(fold)}
          className="flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-2 text-left"
        >
          <SectionRing />
          <span className="shrink-0 text-[10px] font-semibold tracking-[0.08em] text-accent uppercase">{label}</span>
          {folded ? <ChevronRight size={11} strokeWidth={2.5} className="shrink-0 text-faint" /> : <ChevronDown size={11} strokeWidth={2.5} className="shrink-0 text-faint" />}
          {folded && count > 0 && <span className="text-[10px] font-semibold tracking-[0.08em] text-faint">{count}</span>}
          <span data-section-rule aria-hidden className="ml-0.5 h-px min-w-0 flex-1 bg-edge" />
        </button>
        {action}
      </div>
      {!folded && children}
    </div>
  );
}

export function Row({ c }: { c: Conversation }) {
  const t = useT();
  const active = useRoute() === c.id;
  const running = useStore((s) => isRunning(s.app, c.id));
  const waiting = useStore((s) => pendingFor(s.app, c.id));
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(c.title);
  const [confirm, setConfirm] = useState(false);
  const unread = !active && isUnread(c);
  const advanced = useViewMode() === "advanced";
  const lang = useLang();
  const now = useRowClock();
  const [menu, setMenu] = useState(false);
  const label = useProjectName();
  const project = chatProject(c);
  const startEditing = () => {
    setTitle(c.title);
    setEditing(true);
  };
  const saveTitle = () => {
    setEditing(false);
    const v = title.trim();
    if (!v || v === c.title) return setTitle(c.title);
    patchLocalConversation(c.id, { title: v });
    api().patchConversation(c.id, { title: v }).catch((e) => toast(errorText(e)));
  };
  return (
    <div
      onContextMenu={(e) => {
        if (editing) return;
        e.preventDefault();
        setMenu(true);
      }}
      // Drag a chat onto a project's row to move it there (a temporary chat is never filed).
      draggable={!editing && !isTemporary(c)}
      onDragStart={(e) => {
        e.dataTransfer.setData(CHAT_DRAG, c.id);
        e.dataTransfer.effectAllowed = "move";
        // The row itself as the picture, not the link's address.
        e.dataTransfer.setDragImage?.(e.currentTarget, 12, 12);
      }}
      className={cx("group/row relative flex items-center rounded-lg border", active ? "border-edge bg-raised" : "border-transparent hover:bg-raised")}
    >
      {editing ? (
        <input
          autoFocus
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onFocus={(e) => e.currentTarget.select()}
          onBlur={saveTitle}
          onKeyDown={(e) => {
            if (e.key === "Enter") saveTitle();
            if (e.key === "Escape") {
              setTitle(c.title);
              setEditing(false);
            }
          }}
          aria-label={t("Chat title")}
          className="mx-1 my-0.5 min-w-0 flex-1 rounded border border-accent bg-bg px-1.5 py-1 text-[13px] outline-none"
        />
      ) : (
        <a
          href={`#/c/${c.id}`}
          className={cx("flex min-w-0 flex-1 items-center gap-2 px-2 py-(--row-y) leading-[18px] text-[13px] select-none", unread && "font-semibold")}
          onDoubleClick={startEditing}
          onClick={(e) => {
            // ⇧-click pins or unpins, as in today's sidebar (⌥-click too).
            if (!e.shiftKey && !e.altKey) return;
            e.preventDefault();
            patchLocalConversation(c.id, { pinned: !c.pinned });
            api().patchConversation(c.id, { pinned: !c.pinned }).catch((err) => toast(errorText(err)));
          }}
        >
          <span className="flex min-w-0 flex-1 flex-col">
            <span title={c.title || undefined} className="truncate">{c.title || t("New chat")}</span>
            {advanced && project && <span className="truncate text-[12px] font-normal text-muted">{label(project)}</span>}
          </span>
          {running && <Spinner className="shrink-0 text-accent" />}
          {waiting > 0 && <span className="h-2 w-2 shrink-0 rounded-full bg-warn" title={t("Waits for your answer")} />}
          {unread && !running && !waiting && <span className="h-2 w-2 shrink-0 rounded-full bg-accent" title={t("New since you last looked")} />}
          <span className="shrink-0 text-[11.5px] font-normal text-faint tabular-nums">{relativeAge(c.updated_at, now, lang)}</span>
        </a>
      )}
      {!editing && <ChatMenu c={c} onRename={startEditing} onDelete={() => setConfirm(true)} open={menu} onOpenChange={setMenu} />}
      {confirm && <ConfirmDelete c={c} onClose={() => setConfirm(false)} />}
    </div>
  );
}

/** A chat's actions: in the sidebar row, and as the top bar's "…" (today's View menu items for a session). */
/** `transcript`: the chat header's menu, which starts with the chat's own transcript view (today's «…» menu). */
export function ChatMenu({ c, onRename, onDelete, trigger, open, onOpenChange, transcript }: { c: Conversation; onRename: () => void; onDelete: () => void; trigger?: string; open?: boolean; onOpenChange?: (open: boolean) => void; transcript?: boolean }) {
  const t = useT();
  const running = useStore((s) => isRunning(s.app, c.id));
  const [stopping, setStopping] = useState(false);
  const patch = (p: Parameters<typeof patchLocalConversation>[1]) => {
    patchLocalConversation(c.id, p);
    api().patchConversation(c.id, p).catch((e) => toast(errorText(e)));
  };
  const stop = () => api().stop(c.id).then(() => undefined, (e) => toast(errorText(e)));
  const button = (
    <DropdownMenu.Trigger asChild>
      <button type="button" aria-label={t("Chat actions")} className={trigger ?? "mr-1 inline-flex h-6 w-6 shrink-0 items-center justify-center rounded text-faint opacity-0 group-hover/row:opacity-100 hover:text-ink focus:opacity-100 data-[state=open]:opacity-100"}>
        <MoreHorizontal size={15} />
      </button>
    </DropdownMenu.Trigger>
  );
  const exportAs = (format: "md" | "json") =>
    api()
      .exportText(c.id, format)
      .then((text) => saveExport(text, c.title || t("New chat"), format, t("Export")))
      .then((path) => path && toast(t("Chat exported.")), (e) => toast(errorText(e)));
  // A temporary chat (1.39.0) is never pinned, filed or archived: the host keeps it only in memory (§4.7).
  const saved = !isTemporary(c);
  return (
    <>
    {stopping && (
      <ConfirmDialog
        title={t("Stop Arc in “{name}”?", { name: c.title || t("New chat") })}
        text={t("Arc stops the answer and any project work of this chat. What it already wrote stays.")}
        action={t("Stop")}
        danger
        onConfirm={stop}
        onClose={() => setStopping(false)}
      />
    )}
    <DropdownMenu.Root open={open} onOpenChange={onOpenChange}>
      {/* The row's ⋯ has a tip (the chat header's, `trigger`, stays as it was). Tip goes around the trigger: it
          passes no props on, so the trigger must be its child, not its parent. */}
      {trigger ? button : <Tip text={t("Chat actions")}>{button}</Tip>}
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" className={menuContent}>
          {transcript && <TranscriptItems id={c.id} />}
          {running && (
            <>
              <MenuItem onSelect={() => setStopping(true)}>
                <CircleStop size={14} />
                {t("Stop Arc…")}
              </MenuItem>
              <MenuSeparator />
            </>
          )}
          <MenuItem onSelect={onRename}>
            <Pencil size={14} />
            {t("Rename")}
          </MenuItem>
          {saved && (
          <MenuItem onSelect={() => patch({ pinned: !c.pinned })}>
            {c.pinned ? <PinOff size={14} /> : <Pin size={14} />}
            {c.pinned ? t("Unpin") : t("Pin")}
          </MenuItem>
          )}
          {saved && <MoveToProject c={c} />}
          <DropdownMenu.Sub>
            <DropdownMenu.SubTrigger className={menuItem}>
              <Download size={14} />
              {t("Export")}
              <ChevronRight size={13} className="ml-auto" />
            </DropdownMenu.SubTrigger>
            <DropdownMenu.Portal>
              <DropdownMenu.SubContent className={menuContent}>
                <MenuItem onSelect={() => void exportAs("md")}>{t("Markdown (.md)")}</MenuItem>
                <MenuItem onSelect={() => void exportAs("json")}>{t("JSON (.json)")}</MenuItem>
              </DropdownMenu.SubContent>
            </DropdownMenu.Portal>
          </DropdownMenu.Sub>
          {saved && (
          <MenuItem onSelect={() => patch(archivePatch(c, !c.archived))}>
            {c.archived ? <ArchiveRestore size={14} /> : <Archive size={14} />}
            {c.archived ? t("Restore") : t("Archive")}
          </MenuItem>
          )}
          <DropdownMenu.Separator className="my-1 h-px bg-line" />
          <MenuItem danger onSelect={onDelete}>
            <Trash2 size={14} />
            {t("Delete")}
          </MenuItem>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
    </>
  );
}

/**
 * «Move to project ›»: every project the list shows, then «Chat». A chat whose job already worked in a folder cannot
 * go back to «Chat» (its next job would work there again); it can go to another project, where its next jobs work.
 */
function MoveToProject({ c }: { c: Conversation }) {
  const t = useT();
  const label = useProjectName();
  const owned = useHostProjects((s) => s.owned);
  const all = useStore((s) => s.app.conversations);
  const saved = useProjectOrder();
  const here = chatProject(c);
  const latest = new Map<string, number>(owned.map((id) => [id, 0]));
  for (const x of Object.values(all)) {
    // Projects only: a lane's chats count for its project (state/lanes.ts).
    const p = !x.archived && chatProject(x);
    if (p) latest.set(sectionOf(p), Math.max(latest.get(sectionOf(p)) ?? 0, x.updated_at));
  }
  const active = useEntered((s) => s.active);
  const ids = orderProjects([...latest.keys()], saved, (id) => latest.get(id) ?? 0, active, label);
  // As Hermes (session-actions-menu): every other project, never the current one nor «Chat».
  const targets = ids.filter((id) => id !== here);
  return (
    <DropdownMenu.Sub>
      <DropdownMenu.SubTrigger className={menuItem}>
        <FolderIcon size={14} />
        {t("Move to project")}
        <ChevronRight size={13} className="ml-auto" />
      </DropdownMenu.SubTrigger>
      <DropdownMenu.Portal>
        <DropdownMenu.SubContent className={cx(menuContent, "max-h-80 max-w-72 overflow-y-auto")}>
          {targets.map((id) => (
            <MenuItem key={id} onSelect={() => moveChat(c, id, moved(t, c, label(id)))}>
              <FolderIcon size={14} />
              <span className="truncate">{label(id)}</span>
            </MenuItem>
          ))}
          {!targets.length && <MenuItem disabled>{t("No other projects")}</MenuItem>}
        </DropdownMenu.SubContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Sub>
  );
}

/** The chat's own transcript view, at the top of its header's «…» menu (today's loader.js). */
function TranscriptItems({ id }: { id: string }) {
  const t = useT();
  const level = useLevel(id);
  return (
    <>
      <MenuLabel>{t("Transcript view")}</MenuLabel>
      <DropdownMenu.RadioGroup value={level} onValueChange={(v) => setChatLevel(id, v as Level)}>
        {LEVELS.map((value) => (
          <DropdownMenu.RadioItem key={value} value={value} className={menuItem}>
            <span className="w-3.5">
              <DropdownMenu.ItemIndicator>
                <Check size={14} />
              </DropdownMenu.ItemIndicator>
            </span>
            {t(LEVEL_NAME[value])}
          </DropdownMenu.RadioItem>
        ))}
      </DropdownMenu.RadioGroup>
      <MenuSeparator />
    </>
  );
}

export function ConfirmDelete({ c, onClose }: { c: Conversation; onClose: () => void }) {
  const t = useT();
  const active = useRoute() === c.id;
  const remove = async () => {
    try {
      await api().deleteConversation(c.id);
      // A temporary chat is in no list, and no event says it went: this page forgets it itself.
      if (isTemporary(c)) forgetTemporary(c.id);
      useStore.setState((s) => {
        const { [c.id]: _gone, ...conversations } = s.app.conversations;
        return { app: { ...s.app, conversations } };
      });
      if (active) navigate(null);
    } catch (e) {
      toast(errorText(e));
    }
  };
  return (
    <ConfirmDialog
      title={t("Delete this chat?")}
      text={t("“{title}” and its attached files are deleted. Project folders on this Mac are never deleted with a chat.", { title: c.title })}
      action={t("Delete")}
      danger
      onConfirm={remove}
      onClose={onClose}
    />
  );
}

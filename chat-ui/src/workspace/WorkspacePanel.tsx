import { Suspense, useEffect } from "react";
import { DropdownMenu } from "radix-ui";
import { Check, Eraser, Maximize2, Minimize2, PanelRightClose, Plus, X } from "lucide-react";
import { useFrame } from "@/frame/Frame";
import { onCommand, runCommand } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { Collapse, cx, IconButton, menuContent, menuItem } from "@/kit";
import { PREFS } from "@/settings/prefs";
import { useStore } from "@/state/store";
import { ActivityPanel } from "./activity/ActivityPanel";
import { askAddress, BrowserPanel } from "./browser/BrowserPanel";
import { showPage, useDeliveredPage, useLeaveChatPage } from "./browser/delivered";
import { openAttachment } from "./files/attachment";
import { ChangesPanel } from "./changes/ChangesPanel";
import { jobRows, totals } from "./changes/rows";
import { DragEdge } from "./DragEdge";
import { chatJobs, isRunning } from "./jobs";
import { keyAction } from "./keys";
import { FilesPanel, TerminalPanel } from "./panels";
import { SECTIONS, type Section } from "./layout/tabs";
import { covered, dragPanel, fit } from "./layout/widths";
import { Loading } from "./Loading";
import { SECTION_META } from "./sections";
import { closeTab, openSection, setPanelWidth, toggleBottom, toggleExpanded, togglePanel, useWorkspace } from "./store";
import { useShells } from "./terminal/tabs";
import { useWindowSize } from "./useWindowSize";

/** 6a's sessions column is this wide when shown (Sidebar.tsx). */
const SIDEBAR_WIDTH = 264;

const VIEWS: Record<Section, React.ComponentType> = {
  changes: ChangesPanel,
  browser: BrowserPanel,
  files: FilesPanel,
  terminal: TerminalPanel,
  activity: ActivityPanel,
};

/** The section's name in the shell's «panel» command (bridge.d.ts): Activity is «background» there. */
const panelArg = (s: Section) => (s === "activity" ? "background" : s);

/**
 * The side panel at the window's right (ChatPanelHost.swift): every open section is a tab, the «+»
 * menu opens the others, the bar's right end has Clear, Expand and Hide; its left edge is dragged.
 * `away`: a page takes the conversation's place; the panel hides as when closed, Files kept.
 */
export function WorkspacePanel({ away = false }: { away?: boolean }) {
  const t = useT();
  const { sidebar } = useFrame();
  const { open, tabs, expanded, width, unsaved } = useWorkspace();
  const win = useWindowSize();
  const side = sidebar ? SIDEBAR_WIDTH : null;
  const shown = fit(side, width, win.width).panel;
  const over = covered(side, width, win.width) > 0;
  const shell = useShells((s) => s.shown);
  useDeliveredPage();
  useLeaveChatPage();

  // The keys go through the frame's commands, as the shell's View menu does.
  useEffect(() => {
    const off = [
      onCommand("panel", (arg) => {
        const section = SECTIONS.find((s) => panelArg(s) === arg);
        if (section) openSection(section);
        if (section === "browser") askAddress();
      }),
      onCommand("toggle-panel", () => togglePanel()),
      onCommand("toggle-terminal", () => toggleBottom()),
      // An answer's «Open» link: the host already served the page on a loopback port (6a's answerLinks).
      onCommand("open-url", (url) => (url ? showPage(url) : false)),
      // A chat file card's Open: a document in Files, read only; anything else stays with the chat's preview.
      onCommand("open-attachment", (id) => (id ? openAttachment(id) : false)),
    ];
    const key = (e: KeyboardEvent) => {
      const a = keyAction(e);
      if (!a) return;
      e.preventDefault();
      if (a.kind === "section") runCommand("panel", panelArg(a.section));
      else runCommand(a.kind === "panel" ? "toggle-panel" : a.kind === "bottom" ? "toggle-terminal" : "toggle-sidebar");
    };
    window.addEventListener("keydown", key);
    return () => {
      off.forEach((f) => f());
      window.removeEventListener("keydown", key);
    };
  }, []);

  // Files stays mounted while its tab is open, even with the panel hidden: its unsaved edit and quit
  // question live there. The panel is then hidden, not removed, so Files keeps its place in the tree.
  const keepFiles = tabs.open.includes("files");
  const closed = away || !open || !tabs.selected;
  const View = tabs.selected && tabs.selected !== "files" ? VIEWS[tabs.selected] : null;
  const floating = expanded || over;
  // It slides in and out (Collapse, the motion tokens); closed, it is gone, or kept hidden while Files is open.
  return (
    <Collapse open={!closed} keep={keepFiles}>
    <aside
      aria-label={t("Side panel")}
      className={cx("flex min-h-0 shrink-0 flex-col border-l border-line bg-bg", floating ? "absolute inset-y-0 right-0 z-30 shadow-pop" : "relative")}
      style={expanded ? { left: side ?? 0 } : { width: shown }}
    >
      {!expanded && <DragEdge side="left" label={t("Edge of the side panel")} onDrag={(d) => setPanelWidth(dragPanel(width + d, side ?? 0, win.width))} onReset={() => setPanelWidth(PREFS.EarendelPanelWidth.standard)} />}
      <div className="flex h-10 shrink-0 items-center gap-0.5 border-b border-line px-1.5">
        <div role="tablist" aria-label={t("Panel sections")} className="flex min-w-0 items-center gap-0.5 overflow-hidden">
          {tabs.open.map((s) => (
            <SectionTab key={s} section={s} selected={s === tabs.selected} dirty={unsaved.includes(s)} />
          ))}
        </div>
        <AddMenu open={tabs.open} />
        <span className="flex-1" />
        {tabs.selected === "terminal" && shell && (
          <IconButton label={t("Clear the terminal")} onClick={() => void import("./terminal/shells").then((m) => m.clearShell(shell))}>
            <Eraser size={15} />
          </IconButton>
        )}
        <IconButton label={expanded ? t("Reduce the panel") : t("Expand the panel")} onClick={toggleExpanded}>
          {expanded ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
        </IconButton>
        <IconButton label={t("Hide the panel") + " (⌥⌘B)"} onClick={togglePanel}>
          <PanelRightClose size={15} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1">
        <Suspense fallback={<Loading />}>
          {View && !closed && <View />}
          {keepFiles && (
            <div hidden={tabs.selected !== "files"} className="h-full">
              <FilesPanel />
            </div>
          )}
        </Suspense>
      </div>
    </aside>
    </Collapse>
  );
}

function SectionTab({ section, selected, dirty }: { section: Section; selected: boolean; dirty: boolean }) {
  const t = useT();
  const meta = SECTION_META[section];
  const Icon = meta.icon;
  const title = t(meta.title);
  return (
    <div className={cx("group/tab flex h-7 min-w-0 items-center rounded-control border text-small", selected ? "shrink-0 border-edge bg-raised text-ink" : "min-w-9 shrink border-transparent text-muted hover:bg-panel hover:text-ink")}>
      <button type="button" role="tab" aria-selected={selected} title={`${title} (⌥⌘${meta.digit})`} onClick={() => openSection(section)} className="flex min-w-0 items-center gap-1.5 py-1 pr-1 pl-2">
        <Icon size={13} className="shrink-0" />
        <span className="max-w-[120px] min-w-0 truncate">{title}</span>
        {dirty && (
          <span className="text-accent" title={t("Unsaved changes")} aria-label={t("Unsaved changes")}>
            ●
          </span>
        )}
      </button>
      <button
        type="button"
        aria-label={t("Close {name}", { name: title })}
        onClick={() => closeTab(section)}
        className="mr-1 inline-flex h-4 w-4 items-center justify-center rounded-chip text-faint opacity-0 group-hover/tab:opacity-100 hover:bg-line hover:text-ink focus-visible:opacity-100"
      >
        <X size={11} />
      </button>
    </div>
  );
}

/** «+»: every section with its keys; Changes with its line counts, Background activity with what runs; open ones checked. */
function AddMenu({ open }: { open: Section[] }) {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const jobs = chatJobs(conv);
  const last = jobs[0];
  const sum = last ? totals(jobRows(last)) : null;
  const running = jobs.filter(isRunning).length;
  const note: Partial<Record<Section, string>> = {
    changes: sum && (sum.plus || sum.minus) ? `+${sum.plus} −${sum.minus}` : undefined,
    activity: running ? t("{n} running", { n: running }) : undefined,
  };
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button type="button" aria-label={t("Open a section")} title={t("Open a section")} className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-button text-muted hover:bg-panel hover:text-ink">
          <Plus size={15} />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} className={cx(menuContent, "min-w-[250px]")}>
          {SECTIONS.map((s) => {
            const meta = SECTION_META[s];
            const Icon = meta.icon;
            return (
              <DropdownMenu.Item key={s} className={menuItem} onSelect={() => openSection(s)}>
                <span className="w-3.5">{open.includes(s) && <Check size={13} />}</span>
                <Icon size={14} className="text-muted" />
                <span className="flex-1">{t(meta.title)}</span>
                {note[s] && <span className="text-caption text-muted tabular-nums">{note[s]}</span>}
                <span className="text-caption text-faint">⌥⌘{meta.digit}</span>
              </DropdownMenu.Item>
            );
          })}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

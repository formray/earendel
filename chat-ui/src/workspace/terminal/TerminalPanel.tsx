import { useEffect, useRef, useState } from "react";
import { AlertTriangle, MessageSquarePlus, Plus, ShieldCheck, Square, X } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx, IconButton } from "@/kit";
import { currentRoute, useRoute } from "@/state/route";
import { useStore } from "@/state/store";
import { project } from "../api";
import { latestProjectJob } from "../jobs";
import { StopArcConfirm } from "../StopArc";
import { ArcCommands } from "./ArcCommands";
import { Sessions } from "./Sessions";
import { addSelection } from "./selection";
import { attachShell, closeShell, interrupt, openShell } from "./shells";
import { useShells, type ShellTab } from "./tabs";

/** Today's terminal section: «Arc's commands» first, then the person's shells, with «+» and Stop. */
export function TerminalPanel() {
  const t = useT();
  const { shells, shown } = useShells();
  const active = shells.find((s) => s.id === shown) ?? null;
  const route = useRoute();
  const conv = useStore((s) => s.conv?.conversation.id === route ? s.conv : null);
  const chat = conv?.conversation;
  const latest = active && latestProjectJob(conv);
  const [asking, setAsking] = useState(false);
  const create = () => {
    if (currentRoute() !== route || (route && useStore.getState().conv?.conversation.id !== route)) return;
    void openShell(route);
  };

  // The panel's Stop is a person's shell's Ctrl-C only; Arc's work stops from the chat's own Stop (founder,
  // 2026-12-08: the panel's Stop on «Arc's commands» doubled the chat's, and was too large).
  const stop = active && { enabled: !active.ended, help: t("Stops the running command (Ctrl-C)"), run: () => interrupt(active.id) };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-1 border-b border-line px-2">
        <div role="tablist" aria-label={t("Terminals")} className="flex min-w-0 items-center gap-0.5 overflow-x-auto [scrollbar-width:none]">
          <Tab selected={!active} title={t("Arc's commands")} onSelect={() => useShells.setState({ shown: null })} />
          {shells.map((s) => (
            <Tab
              key={s.id}
              selected={s.id === shown}
              title={s.ended ? s.title + (s.session ? t(" · disconnected") : t(" · ended")) : s.title}
              tooltip={s.session ? [s.title, s.session.host, s.session.folder, s.cwd].filter(Boolean).join(" · ") : s.fenced ? t("{folder} · Protected level", { folder: s.cwd }) : s.cwd}
              detach={!!s.session && !s.ended}
              fenced={s.fenced}
              working={!s.ended}
              onSelect={() => useShells.setState({ shown: s.id })}
              onClose={() => closeShell(s.id)}
            />
          ))}
        </div>
        <IconButton label={route ? t("New terminal in the project folder") : t("New terminal in the default folder")} disabled={!!route && !chat} onClick={create}>
          <Plus size={15} />
        </IconButton>
        <Sessions key={JSON.stringify([route, chat?.project])} conversation={chat?.id ?? ""} project={chat?.project ?? ""} />
        <span className="flex-1" />
        {stop && (
          <IconButton label={stop.help} disabled={!stop.enabled} onClick={stop.run}>
            <Square size={10} fill="currentColor" />
          </IconButton>
        )}
      </div>
      {active?.cwd && (
        <ShellFolders key={JSON.stringify([chat?.id, chat?.project, latest?.id, latest?.status])}
          tab={active} conversation={chat?.id} onNew={create} />
      )}
      {active?.session?.kind === "ssh" && !active.ended && (
        <span className="shrink-0 truncate border-b border-line px-3 py-1 text-[12px] font-medium text-accent">
          SSH · {active.session.host} · {active.session.folder}
        </span>
      )}
      <div className="min-h-0 flex-1">{active ? <ShellView key={active.id} id={active.id} /> : <ArcCommands onStop={() => setAsking(true)} />}</div>
      {asking && conv && (
        <StopArcConfirm conversation={conv.conversation.id} onClose={() => setAsking(false)} />
      )}
    </div>
  );
}

/** The PTY's starting folder never follows navigation or a later cd. Resolve the new target
 * through the same conversation as POST /terminals, including moved chats and worktrees. */
function ShellFolders({ tab, conversation, onNew }: { tab: ShellTab; conversation?: string; onNew: () => void }) {
  const t = useT();
  const { cwd } = tab;
  const [folder, setFolder] = useState<string | null | undefined>(conversation ? undefined : null);
  useEffect(() => {
    if (!conversation) return;
    let live = true;
    project.info(conversation).then(
      info => { if (live) setFolder(info.exists && info.dir ? info.dir : info.dir ? "" : null); },
      () => { if (live) setFolder(""); },
    );
    return () => { live = false; };
  }, [conversation]);

  const differs = !!folder && cwd !== folder;
  const target = folder === undefined ? t("Loading…") : folder === null ? t("No project") : folder || t("Project folder unavailable");
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-1 border-b border-line px-3 py-1 text-[11.5px] text-muted">
      <div className="flex min-w-0 flex-[1_1_230px] items-center gap-2">
        <span className={cx("flex shrink-0 items-center gap-1", differs && "font-medium text-warn")}>
          {differs && <AlertTriangle size={13} aria-hidden />}
          {differs ? t("Different starting folder") : t("Starting folder")}
        </span>
        <span title={cwd} dir="rtl" className="truncate text-left text-ink"><bdi dir="ltr">{cwd}</bdi></span>
      </div>
      <div className="flex min-w-0 flex-[1_1_260px] items-center gap-2">
        <span className="shrink-0">{t("Current project")}</span>
        <span title={target} dir="rtl" className="truncate text-left text-ink"><bdi dir="ltr">{target}</bdi></span>
        {differs && (
          <button type="button" className="ml-auto shrink-0 rounded px-1 text-accent hover:underline" title={folder} onClick={onNew}>
            {t("New terminal here")}
          </button>
        )}
        {tab.session && !tab.selected && !differs && (
          <span className="ml-auto shrink-0">{t("⌥ Drag to select")}</span>
        )}
        {tab.selected && !differs && (
          <button type="button" className="focus-ring ml-auto flex shrink-0 items-center gap-1 rounded px-1 font-medium text-accent hover:underline"
            title={t("Append only this selection to the draft. Nothing is sent.")}
            onMouseDown={event => event.preventDefault()} onClick={() => addSelection(tab, folder)}>
            <MessageSquarePlus aria-hidden size={13} />{t("Add to chat")}
          </button>
        )}
      </div>
    </div>
  );
}

function Tab({ selected, title, tooltip, fenced, working, detach, onSelect, onClose }: { selected: boolean; title: string; tooltip?: string; fenced?: boolean; working?: boolean; detach?: boolean; onSelect: () => void; onClose?: () => void }) {
  const t = useT();
  const tab = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (selected) tab.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [selected]);
  return (
    <div
      ref={tab}
      className={cx(
        // A real border, not a 1 px shadow ring: WebKit left light dots at the ring's rounded corners in the dark
        // theme (founder, 2026-12-08).
        "group/tab flex h-7 max-w-[160px] items-center rounded-control border text-small",
        selected ? "min-w-[64px] shrink-0 border-edge bg-raised text-ink" : "min-w-10 shrink border-transparent text-muted hover:bg-panel hover:text-ink",
      )}
    >
      <button type="button" role="tab" aria-selected={selected} title={tooltip} onClick={onSelect} className="flex min-w-0 flex-1 items-center gap-1.5 px-2 py-1 text-left">
        {working !== undefined && <span className={cx("h-1.5 w-1.5 shrink-0 rounded-full", working ? "bg-ok" : "bg-faint")} aria-hidden />}
        <span className="truncate">{title}</span>
        {fenced && <ShieldCheck size={11} className="shrink-0 text-faint" aria-label={t("Protected level")} />}
      </button>
      {onClose && (
        <button
          type="button"
          aria-label={detach ? t("Detach {name}", { name: title }) : t("Close {name}", { name: title })}
          title={detach ? t("Disconnect and leave the session running") : undefined}
          onClick={onClose}
          className="mr-1 inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-chip text-faint opacity-0 group-hover/tab:opacity-100 hover:bg-line hover:text-ink focus-visible:opacity-100"
        >
          <X size={11} />
        </button>
      )}
    </div>
  );
}

/** One shell's screen: its xterm moves in here and leaves (still running) when the view goes. */
function ShellView({ id }: { id: string }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => (box.current ? attachShell(id, box.current) : undefined), [id]);
  return <div ref={box} className="h-full w-full overflow-hidden bg-[#081321] py-1 pl-2" />;
}

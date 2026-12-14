import { useEffect, useRef, useState } from "react";
import { Plus, ShieldCheck, Square, X } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx, IconButton } from "@/kit";
import { useStore } from "@/state/store";
import { StopArcConfirm } from "../StopArc";
import { ArcCommands } from "./ArcCommands";
import { attachShell, closeShell, interrupt, openShell } from "./shells";
import { useShells } from "./tabs";

/** Today's terminal section: «Arc's commands» first, then the person's shells, with «+» and Stop. */
export function TerminalPanel() {
  const t = useT();
  const { shells, shown } = useShells();
  const active = shells.find((s) => s.id === shown) ?? null;
  const conv = useStore((s) => s.conv);
  const [asking, setAsking] = useState(false);

  // The panel's Stop is a person's shell's Ctrl-C only; Arc's work stops from the chat's own Stop (founder,
  // 2026-12-08: the panel's Stop on «Arc's commands» doubled the chat's, and was too large).
  const stop = active && { enabled: !active.ended, help: t("Stops the running command (Ctrl-C)"), run: () => interrupt(active.id) };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-1 border-b border-line px-2">
        <div role="tablist" aria-label={t("Terminals")} className="flex min-w-0 items-center gap-0.5 overflow-hidden">
          <Tab selected={!active} title={t("Arc's commands")} onSelect={() => useShells.setState({ shown: null })} />
          {shells.map((s) => (
            <Tab
              key={s.id}
              selected={s.id === shown}
              title={s.ended ? s.title + t(" · ended") : s.title}
              tooltip={s.fenced ? t("{folder} · Protected level", { folder: s.cwd }) : s.cwd}
              fenced={s.fenced}
              working={!s.ended}
              onSelect={() => useShells.setState({ shown: s.id })}
              onClose={() => closeShell(s.id)}
            />
          ))}
        </div>
        <IconButton label={t("New terminal in the project folder")} onClick={() => void openShell(conv?.conversation.id ?? null)}>
          <Plus size={15} />
        </IconButton>
        <span className="flex-1" />
        {stop && (
          <IconButton label={stop.help} disabled={!stop.enabled} onClick={stop.run}>
            <Square size={10} fill="currentColor" />
          </IconButton>
        )}
      </div>
      <div className="min-h-0 flex-1">{active ? <ShellView key={active.id} id={active.id} /> : <ArcCommands onStop={() => setAsking(true)} />}</div>
      {asking && conv && (
        <StopArcConfirm conversation={conv.conversation.id} onClose={() => setAsking(false)} />
      )}
    </div>
  );
}

function Tab({ selected, title, tooltip, fenced, working, onSelect, onClose }: { selected: boolean; title: string; tooltip?: string; fenced?: boolean; working?: boolean; onSelect: () => void; onClose?: () => void }) {
  const t = useT();
  return (
    <div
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
          aria-label={t("Close {name}", { name: title })}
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

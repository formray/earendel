import type { ReactNode } from "react";
import { Activity, Brain, CalendarClock, CircleHelp, LayoutGrid, Link, Network, Package } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { openPage, usePage, usePageAvailable } from "./route";

/**
 * The pages above the chats, as the sidebar's own rows in today's order (WorkspaceViews.swift); the open one is
 * marked. Capabilities and Connectors are 6b's registered pages: their rows show once registered.
 */
const PLACES: { name: string; label: string; icon: ReactNode }[] = [
  { name: "agents", label: "Agents", icon: <Network size={15} /> },
  { name: "artifacts", label: "Artifacts", icon: <Package size={15} /> },
  { name: "capabilities", label: "Capabilities", icon: <LayoutGrid size={15} /> },
  { name: "routines", label: "Routines", icon: <CalendarClock size={15} /> },
  { name: "memory", label: "Memory", icon: <Brain size={15} /> },
  { name: "activity", label: "Arc’s activity", icon: <Activity size={15} /> },
  { name: "connectors", label: "Connectors", icon: <Link size={15} /> },
];

export const PLACE_LABELS = PLACES.map((p) => p.label);

function Place({ name, label, icon, keys }: { name: string; label: string; icon: ReactNode; keys?: string }) {
  const open = usePage() === name;
  if (!usePageAvailable(name)) return null;
  return (
    <button
      type="button"
      aria-current={open ? "page" : undefined}
      onClick={() => openPage(name)}
      className={cx("flex w-full items-center gap-2 rounded-lg px-2 py-(--row-y) leading-[18px] text-[13px] hover:bg-raised", open ? "bg-raised font-medium text-ink" : "text-muted hover:text-ink")}
    >
      {icon}
      {label}
      {keys && <span className="ml-auto text-[11px] font-normal text-faint">{keys}</span>}
    </button>
  );
}

export function PlaceRows() {
  const t = useT();
  if (!PLACES.length) return null;
  return (
    <div className="space-y-px px-2 pb-1">
      {PLACES.map((p) => (
        <Place key={p.name} name={p.name} label={t(p.label)} icon={p.icon} />
      ))}
    </div>
  );
}

export function HelpRow() {
  const t = useT();
  return <Place name="help" label={t("Help")} icon={<CircleHelp size={15} />} keys="⌘?" />;
}

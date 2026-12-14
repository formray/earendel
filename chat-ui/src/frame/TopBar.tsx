import type { ReactNode } from "react";
import { PanelLeftOpen } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { IconButton } from "@/kit/Button";
import { cx } from "@/kit/cx";
import { useFrame } from "./Frame";

/** Marks an element as part of the window's title bar: the shell drags the window by it. */
export const dragRegion = { "data-tauri-drag-region": "" } as const;

/**
 * The top bar of the main view (52 px). It is the window's title bar in the shell: it drags the window,
 * and when the sidebar is hidden it leaves the first 92 px to the traffic lights and offers to show the
 * sidebar. Put plain text children inside elements with `dragRegion` so they drag too.
 */
export function TopBar({ children, className }: { children: ReactNode; className?: string }) {
  const t = useT();
  const { sidebar, onShowSidebar } = useFrame();
  return (
    <header
      {...dragRegion}
      className={cx("flex h-[var(--topbar)] shrink-0 items-center gap-2 border-b border-line pr-3", sidebar ? "pl-3" : "pl-[calc(var(--traffic-inset)+12px)]", className)}
    >
      {!sidebar && (
        <IconButton label={t("Show the sidebar")} onClick={onShowSidebar}>
          <PanelLeftOpen size={16} />
        </IconButton>
      )}
      {children}
    </header>
  );
}

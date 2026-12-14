import { PanelBottom, PanelRight } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx, IconButton } from "@/kit";
import { toggleBottom, togglePanel, useWorkspace } from "./store";

/** The header's toggles for the bottom terminal (⌃⌘T) and the side panel (⌥⌘B), in the accent while shown. */
export function WorkspaceToggles() {
  const t = useT();
  const bottom = useWorkspace((s) => s.bottom);
  const panel = useWorkspace((s) => s.open);
  return (
    <div className="flex shrink-0 items-center gap-0.5">
      <IconButton label={(bottom ? t("Hide the terminal") : t("Show the terminal")) + " (⌃⌘T)"} aria-pressed={bottom} className={cx(bottom && "text-accent")} onClick={toggleBottom}>
        <PanelBottom size={16} />
      </IconButton>
      <IconButton label={(panel ? t("Hide the panel") : t("Show the panel")) + " (⌥⌘B)"} aria-pressed={panel} className={cx(panel && "text-accent")} onClick={togglePanel}>
        <PanelRight size={16} />
      </IconButton>
    </div>
  );
}

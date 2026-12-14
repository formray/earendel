import { Suspense } from "react";
import { Collapse } from "@/kit";
import { useT } from "@/i18n/i18n";
import { PREFS } from "@/settings/prefs";
import { DragEdge } from "./DragEdge";
import { dragTerminal, fitTerminal } from "./layout/widths";
import { Loading } from "./Loading";
import { TerminalPanel } from "./panels";
import { setBottomHeight, useWorkspace } from "./store";
import { useWindowSize } from "./useWindowSize";

/** The terminals across the window's bottom (layout Develop, ⌃⌘T); the columns above keep their minimum height. */
export function BottomTerminal() {
  const t = useT();
  const { bottom, bottomHeight } = useWorkspace();
  const win = useWindowSize();
  const height = fitTerminal(bottomHeight, win.height);
  // It slides up and down (Collapse, the motion tokens) and is gone once closed.
  return (
    <Collapse open={bottom && height > 0} axis="y">
    <section aria-label={t("Terminal")} className="relative shrink-0 border-t border-line bg-bg" style={{ height }}>
      <DragEdge side="top" label={t("Edge of the terminal")} onDrag={(d) => setBottomHeight(dragTerminal(bottomHeight + d, win.height))} onReset={() => setBottomHeight(PREFS.EarendelTerminalHeight.standard)} />
      <Suspense fallback={<Loading />}>
        <TerminalPanel />
      </Suspense>
    </section>
    </Collapse>
  );
}

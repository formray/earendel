import { useEffect, type ReactNode } from "react";
import { ArrowLeft } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { IconButton } from "@/kit/Button";
import { cx } from "@/kit/cx";
import { dragRegion, TopBar } from "./TopBar";

/**
 * A page in the main view's place, beside the sidebar: the top bar with Back (also Esc, unless a dialog,
 * a menu or a field uses it), the title and the page's actions, then one readable column and an optional
 * side panel (`aside`).
 */
export function PageFrame({ title, actions, wide, aside, onBack, children }: { title: string; actions?: ReactNode; wide?: boolean; aside?: ReactNode; onBack?: () => void; children: ReactNode }) {
  const t = useT();
  useEffect(() => {
    if (!onBack) return;
    const key = (e: KeyboardEvent) => {
      const typing = e.target instanceof Element && e.target.closest("input,textarea,select,[contenteditable=true]");
      if (e.key !== "Escape" || e.defaultPrevented || typing || document.querySelector("[role=dialog],[role=alertdialog],[role=menu],[role=listbox]")) return;
      onBack();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onBack]);
  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <TopBar>
        {onBack && (
          <IconButton label={t("Back to the chat (Esc)")} onClick={onBack}>
            <ArrowLeft size={16} />
          </IconButton>
        )}
        <h1 {...dragRegion} className="min-w-0 truncate px-1 text-[14px] font-semibold">
          {title}
        </h1>
        <div className="ml-auto flex items-center gap-1.5">{actions}</div>
      </TopBar>
      <div className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1 overflow-y-auto">
          <div className={cx("mx-auto px-6 pt-6 pb-16", wide ? "max-w-5xl" : "max-w-3xl")}>{children}</div>
        </div>
        {aside}
      </div>
    </main>
  );
}

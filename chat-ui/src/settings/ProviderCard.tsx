import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Badge, cx } from "@/kit";
import { ProviderLogo } from "./ProviderLogo";

/** One provider in Models › Cloud providers (today's SettingsProviderCard): logo, name, how it signs in, where it stands; opens to its rows. */
export function ProviderCard({
  id,
  title,
  chip,
  line,
  problem,
  action,
  open,
  onOpen,
  children,
}: {
  id: string;
  title: string;
  chip?: string;
  line: string;
  problem?: boolean;
  action?: ReactNode;
  open: boolean;
  onOpen: (open: boolean) => void;
  children: ReactNode;
}) {
  const t = useT();
  return (
    <div data-provider={id} data-setting={SETTING[id]} className="border-b border-line last:border-0">
      <div className="flex items-center gap-3 px-4 py-3">
        <button
          type="button"
          aria-expanded={open}
          aria-label={t("Open {name}", { name: title })}
          onClick={() => onOpen(!open)}
          className="flex min-w-0 flex-1 items-center gap-3 text-left focus-visible:outline-2 focus-visible:outline-accent"
        >
          <ProviderLogo id={id} />
          <span className="min-w-0">
            <span className="flex items-center gap-2 text-[13.5px] font-medium">
              {title}
              {chip && <Badge>{chip}</Badge>}
            </span>
            <span className={cx("mt-0.5 block truncate text-[12.5px]", problem ? "text-warn" : "text-muted")}>{line}</span>
          </span>
        </button>
        {action}
        <button type="button" tabIndex={-1} aria-hidden onClick={() => onOpen(!open)} className="text-muted">
          <ChevronRight size={15} className={cx("transition-transform", open && "rotate-90")} />
        </button>
      </div>
      {open && <div className="border-t border-line bg-panel/40 pl-[52px]">{children}</div>}
    </div>
  );
}

/** The search index's items that land on a card. */
const SETTING: Record<string, string> = { chatgpt: "accounts", custom: "customEndpoint" };

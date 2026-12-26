import { useId, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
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
  const details = useId();
  return (
    <div data-provider={id} data-setting={SETTING[id]} className="@container/provider data-[found=true]:bg-accent-soft/60">
      <div className="grid grid-cols-[minmax(0,1fr)_auto_36px] items-center text-[12.5px]">
        <button
          type="button"
          aria-expanded={open}
          aria-label={t("Open {name}", { name: title })}
          aria-describedby={chip ? `${details}-chip ${details}-status` : `${details}-status`}
          aria-controls={open ? details : undefined}
          onClick={() => onOpen(!open)}
          className="focus-ring col-span-full row-start-1 grid min-h-[60px] min-w-0 grid-cols-subgrid items-center rounded-lg text-left hover:bg-panel"
        >
          <span className="col-start-1 flex min-w-0 items-center gap-2 px-1 py-2">
            <ProviderLogo id={id} size={22} />
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-baseline gap-x-1.5">
                <span className="text-[14px] font-semibold">{title}</span>
                {chip && <span id={`${details}-chip`} className="text-[11.5px] text-muted">{chip}</span>}
              </span>
              <span id={`${details}-status`} className={cx("[overflow-wrap:anywhere]", problem ? "block text-warn" : "line-clamp-2 text-muted")}>{line}</span>
            </span>
          </span>
          <ChevronRight size={16} aria-hidden className={cx("pointer-events-none col-start-3 justify-self-center text-muted transition-transform", open && "rotate-90")} />
        </button>
        {action && <div className="relative col-start-2 row-start-1 flex min-w-[76px] justify-center px-1 py-2 @max-[360px]/provider:col-start-1 @max-[360px]/provider:row-start-2 @max-[360px]/provider:justify-start">{action}</div>}
      </div>
      {open && <div id={details} className="mb-2 rounded-lg bg-panel/50 [overflow-wrap:anywhere]">{children}</div>}
    </div>
  );
}

/** The search index's items that land on a card. */
const SETTING: Record<string, string> = { chatgpt: "accounts", openai: "openaiApi", anthropic: "anthropicApi", xai: "xaiApi", custom: "customEndpoint" };

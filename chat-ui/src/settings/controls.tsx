import type { ReactNode } from "react";
import { PlugZap } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Badge, cx } from "@/kit";
import { usePrefs } from "./prefs";
import { settingsItem } from "./registry";

// The Settings window's building blocks: a page, its groups and rows, and the controls a row holds
// (today's SettingsKit.swift). The controls themselves are the kit's (@/kit).

export function Page({ title, summary, children }: { title: string; summary?: string; children: ReactNode }) {
  return (
    <div className="mx-auto max-w-[720px] pb-10">
      <h1 className="text-[20px] font-semibold tracking-tight">{title}</h1>
      {summary && <p className="mt-1 text-[13px] text-muted">{summary}</p>}
      <div className="mt-5 space-y-6">{children}</div>
    </div>
  );
}

/** A page's body under the app's top bar (the title is in the bar): its summary, then its groups. */
export function PageBody({ summary, children }: { summary: string; children: ReactNode }) {
  return (
    <div className="pb-10">
      <p className="text-[13.5px] text-muted">{summary}</p>
      <div className="mt-5 space-y-6">{children}</div>
    </div>
  );
}

export function Group({ title, footnote, children }: { title?: string; footnote?: ReactNode; children: ReactNode }) {
  return (
    <section>
      {title && <h2 className="mb-2 px-1 text-[12.5px] font-semibold text-muted">{title}</h2>}
      <div className="overflow-hidden rounded-xl border border-line bg-raised">{children}</div>
      {footnote && <p className="mt-2 px-1 text-[12px] leading-relaxed text-faint">{footnote}</p>}
    </section>
  );
}

export type Say = { text: string; problem?: boolean } | null;

/**
 * One row: its title and detail (from the search index when `item` names it), the control on the right,
 * and an optional line below (`say`, orange when it is a problem) or content under it (`below`).
 */
export function Row({ item, title, detail, children, below, say }: { item?: string; title?: ReactNode; detail?: ReactNode; children?: ReactNode; below?: ReactNode; say?: Say }) {
  const t = useT();
  const entry = item ? settingsItem(item) : undefined;
  return (
    <div data-setting={item} className="border-b border-line px-4 py-3 last:border-0 data-[found=true]:bg-accent-soft/60">
      <div className="flex items-center gap-6">
        <div className="min-w-0 flex-1">
          <div className="text-[13.5px] font-medium">{title ?? (entry ? t(entry.title) : "")}</div>
          {(detail ?? entry?.detail) && <div className="mt-0.5 text-[12.5px] leading-snug text-muted">{detail ?? t(entry!.detail)}</div>}
          {say && <div className={cx("mt-1 text-[12.5px]", say.problem ? "text-warn" : "text-ok")}>{say.text}</div>}
        </div>
        {children && <div className="flex shrink-0 items-center gap-2">{children}</div>}
      </div>
      {below && <div className="mt-3">{below}</div>}
    </div>
  );
}

/** A thin bar for how much of something is done or used (`fraction` from 0 to 1). */
export function Meter({ fraction, label, width = "w-40" }: { fraction: number; label: string; width?: string }) {
  const part = Math.min(1, Math.max(0, fraction));
  return (
    <div role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(part * 100)} className={cx("h-1.5 overflow-hidden rounded-full bg-line", width)}>
      <div className="h-full rounded-full bg-accent" style={{ width: `${part * 100}%` }} />
    </div>
  );
}

/** What a page shows when the host does not let the chat use its route yet: said plainly, nothing faked. */
export function HostMissing({ what, detail }: { what: string; detail?: string }) {
  const t = useT();
  return (
    <div role="status" className="flex items-start gap-3 rounded-xl border border-dashed border-line bg-panel px-4 py-3 text-[13px]">
      <PlugZap size={16} className="mt-0.5 shrink-0 text-muted" />
      <div>
        <div className="font-medium">{t("{what}: not reachable from this window yet", { what })}</div>
        <div className="mt-0.5 text-[12.5px] text-muted">{detail ?? t("Earendel’s host does not accept the new window’s session for this page. It will work when the host is updated; nothing has been changed.")}</div>
      </div>
    </div>
  );
}

/** A native-only control (the shell gives it): shown, explained, and inactive in a browser. */
export function NeedsApp() {
  const t = useT();
  return <Badge>{t("In the Earendel app")}</Badge>;
}


/**
 * Choices the host keeps (`/preferences`, contract 1.21.0): locked until the host has answered, so nothing is
 * changed on values not yet known; on a host without the route they are not shown, and that is said where they
 * stand: a note (`block`), a note in place of a group's rows (`row`), or a chip in a row's control slot (`inline`,
 * the reason on hover).
 */
export function HostChoices({ what, place = "block", children }: { what: string; place?: "block" | "row" | "inline"; children: ReactNode }) {
  const t = useT();
  const host = usePrefs((s) => s.host);
  const why = t("Earendel’s host does not keep these choices yet. They will work when the host is updated; nothing has been changed.");
  if (host === "missing" && place === "inline") {
    return (
      <span role="status" title={why}>
        <Badge>{t("Needs a newer host")}</Badge>
      </span>
    );
  }
  if (host === "missing" && place === "row") {
    return (
      <div className="border-b border-line px-4 py-3 last:border-0">
        <HostMissing what={what} detail={why} />
      </div>
    );
  }
  if (host === "missing") return <HostMissing what={what} detail={why} />;
  return (
    <fieldset disabled={host === "waiting"} aria-busy={host === "waiting"} className="contents">
      {children}
    </fieldset>
  );
}

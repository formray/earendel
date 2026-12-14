import type { ReactNode } from "react";
import { cx } from "./cx";

/** A titled part of a page or settings section, with an optional hint and action on the right. */
export function Section({ title, hint, action, children, className }: { title?: string; hint?: ReactNode; action?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cx("mb-8", className)}>
      {(title || action) && (
        <div className="mb-2 flex items-end gap-3 px-1">
          <div className="min-w-0">
            {title && <h2 className="text-[13px] font-semibold">{title}</h2>}
            {hint && <p className="mt-0.5 text-[12.5px] text-muted">{hint}</p>}
          </div>
          <div className="ml-auto shrink-0">{action}</div>
        </div>
      )}
      {children}
    </section>
  );
}

/** Rows in one bordered card, divided by hairlines. */
export function List({ children, label }: { children: ReactNode; label?: string }) {
  return (
    <ul aria-label={label} className="divide-y divide-line overflow-hidden rounded-card border border-line bg-raised">
      {children}
    </ul>
  );
}

/** One row of a List: what it is on the left, its control on the right, optional content below. */
export function ListRow({ title, detail, leading, children, below, onClick }: { title: ReactNode; detail?: ReactNode; leading?: ReactNode; children?: ReactNode; below?: ReactNode; onClick?: () => void }) {
  const body = (
    <>
      <div className="flex items-center gap-3">
        {leading && <div className="shrink-0 text-muted">{leading}</div>}
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13.5px] font-medium">{title}</div>
          {detail && <div className="mt-0.5 text-[12.5px] leading-snug text-muted">{detail}</div>}
        </div>
        {children && <div className="flex shrink-0 items-center gap-2">{children}</div>}
      </div>
      {below && <div className="mt-3">{below}</div>}
    </>
  );
  return (
    <li>
      {onClick ? (
        <button type="button" onClick={onClick} className="focus-ring block w-full px-4 py-3 text-left transition-colors hover:bg-panel">
          {body}
        </button>
      ) : (
        <div className="px-4 py-3">{body}</div>
      )}
    </li>
  );
}

/** What a view shows when it has nothing yet: what will be here, and how to start. */
export function EmptyState({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center rounded-card border border-dashed border-line px-6 py-10 text-center">
      {icon && <div className="mb-3 text-faint">{icon}</div>}
      <p className="text-[13.5px] font-medium">{title}</p>
      {children && <div className="mt-1 max-w-sm text-[12.5px] text-muted">{children}</div>}
    </div>
  );
}

/** A line above a view's content: a failure, a warning or a plain note, with an optional action. */
export function Notice({ tone = "bad", children, action }: { tone?: "bad" | "warn" | "plain"; children: ReactNode; action?: ReactNode }) {
  return (
    <div
      role={tone === "bad" ? "alert" : "status"}
      className={cx(
        "mb-4 flex items-start gap-3 rounded-[8px] border px-3 py-2 text-[13px]",
        tone === "bad" && "border-bad/30 bg-bad/6 text-bad",
        tone === "warn" && "border-warn/30 bg-warn/8 text-warn",
        tone === "plain" && "border-line bg-panel text-muted",
      )}
    >
      <div className="min-w-0 flex-1">{children}</div>
      {action}
    </div>
  );
}

export type Tone = "plain" | "ok" | "bad" | "warn" | "accent";

/** A short state next to a name: Running, Failed, New, 3 files. */
export function Badge({ tone = "plain", children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span
      className={cx(
        "inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11.5px] font-medium whitespace-nowrap",
        tone === "plain" && "bg-panel text-muted",
        tone === "ok" && "bg-ok/12 text-ok",
        tone === "bad" && "bg-bad/12 text-bad",
        tone === "warn" && "bg-warn/14 text-warn",
        tone === "accent" && "bg-accent-soft text-accent",
      )}
    >
      {children}
    </span>
  );
}

/** A key or a shortcut as the Mac writes it (⌘K). */
export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="inline-flex min-w-5 items-center justify-center rounded-chip border border-edge bg-panel px-1 font-sans text-[11.5px] text-muted">{children}</kbd>;
}

/** The heading over a group of rows in a sidebar or list: sentence case, quiet. */
export function GroupLabel({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex h-7 items-center gap-2 px-2 text-[12px] font-medium text-faint">
      <span className="min-w-0 truncate">{children}</span>
      {action && <span className="ml-auto">{action}</span>}
    </div>
  );
}

export function Spinner({ className }: { className?: string }) {
  return <span aria-hidden className={cx("arc-spin inline-block h-3 w-3 rounded-full border-[1.5px] border-current border-t-transparent", className)} />;
}

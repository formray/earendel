import { Tabs as RadixTabs } from "radix-ui";
import { cx } from "./cx";
import type { Option } from "./Choice";

/**
 * Tabs over a view's content: the caller renders the content for `value` below. Arrow keys move
 * between tabs (Radix), each tab can carry a count.
 */
export function Tabs<T extends string>({ value, options, onChange, label, compact = false }: { compact?: boolean; value: T; options: (Option<T> & { hint?: string })[]; onChange: (v: T) => void; label: string }) {
  return (
    <RadixTabs.Root value={value} onValueChange={(v) => onChange(v as T)} activationMode="manual">
      <RadixTabs.List aria-label={label} className={compact ? "@container flex gap-1" : "flex gap-4 border-b border-line"}>
        {options.map((o) => (
          <RadixTabs.Trigger
            key={o.id}
            value={o.id}
            className={cx(
              "focus-ring text-muted transition-colors",
              compact
                ? "flex-1 rounded-md py-1 text-[12.5px] font-medium hover:bg-panel data-[state=active]:bg-accent-soft data-[state=active]:text-accent @min-[408px]:flex-none @min-[408px]:px-2.5"
                : "-mb-px inline-flex items-center gap-1.5 border-b-2 border-transparent px-0.5 pt-1 pb-2 text-[13px] hover:text-ink data-[state=active]:border-accent data-[state=active]:font-medium data-[state=active]:text-ink",
            )}
          >
            {o.label}
            {o.hint && <span className="block text-[11.5px] font-normal @min-[408px]:inline @min-[408px]:text-[12.5px]">
              <span className="hidden @min-[408px]:inline"> · </span>{o.hint}
            </span>}
            {/* The space keeps the name "Changes 3" for screen readers; the flex gap draws it. */}
            {o.count != null && <> <span className="rounded-full bg-panel px-1.5 text-[11.5px] tabular-nums text-muted">{o.count}</span></>}
          </RadixTabs.Trigger>
        ))}
      </RadixTabs.List>
    </RadixTabs.Root>
  );
}

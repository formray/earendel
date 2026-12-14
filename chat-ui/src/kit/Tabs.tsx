import { Tabs as RadixTabs } from "radix-ui";
import { cx } from "./cx";
import type { Option } from "./Choice";

/**
 * Tabs over a view's content: the caller renders the content for `value` below. Arrow keys move
 * between tabs (Radix), each tab can carry a count.
 */
export function Tabs<T extends string>({ value, options, onChange, label }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label: string }) {
  return (
    <RadixTabs.Root value={value} onValueChange={(v) => onChange(v as T)} activationMode="manual">
      <RadixTabs.List aria-label={label} className="flex gap-4 border-b border-line">
        {options.map((o) => (
          <RadixTabs.Trigger
            key={o.id}
            value={o.id}
            className={cx(
              "focus-ring -mb-px inline-flex items-center gap-1.5 border-b-2 border-transparent px-0.5 pt-1 pb-2 text-[13px] text-muted transition-colors hover:text-ink",
              "data-[state=active]:border-accent data-[state=active]:font-medium data-[state=active]:text-ink",
            )}
          >
            {o.label}
            {/* The space keeps the name "Changes 3" for screen readers; the flex gap draws it. */}
            {o.count != null && <> <span className="rounded-full bg-panel px-1.5 text-[11.5px] tabular-nums text-muted">{o.count}</span></>}
          </RadixTabs.Trigger>
        ))}
      </RadixTabs.List>
    </RadixTabs.Root>
  );
}

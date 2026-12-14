import { Select as RadixSelect, Switch as RadixSwitch } from "radix-ui";
import { Check, ChevronDown } from "lucide-react";
import { cx } from "./cx";
import { menuContent, menuItem } from "./Menu";

export type Option<T> = { id: T; label: string; count?: number };

/** On or off, said by its label (settings rows, page toggles). */
export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <RadixSwitch.Root
      checked={checked}
      onCheckedChange={onChange}
      aria-label={label}
      disabled={disabled}
      className="focus-ring relative h-5 w-9 shrink-0 rounded-full bg-line transition-colors disabled:opacity-45 data-[state=checked]:bg-fill"
    >
      <RadixSwitch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white shadow-raised transition-transform data-[state=checked]:translate-x-[18px]" />
    </RadixSwitch.Root>
  );
}

/** One of a few choices side by side (appearance, a view's mode). */
export function Segmented<T extends string | number>({ value, options, onChange, label, disabled }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label: string; disabled?: boolean }) {
  return (
    <div role="radiogroup" aria-label={label} className={cx("inline-flex rounded-[8px] border border-edge bg-panel p-0.5", disabled && "opacity-50")}>
      {options.map((o) => (
        <button
          key={String(o.id)}
          type="button"
          role="radio"
          aria-checked={value === o.id}
          disabled={disabled}
          onClick={() => onChange(o.id)}
          className={cx("focus-ring rounded-control px-2.5 py-1 text-[12.5px] whitespace-nowrap transition-colors", value === o.id ? "bg-raised font-medium text-ink shadow-raised" : "text-muted hover:text-ink")}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** Filter chips, each with an optional count; the chosen one is pressed. */
export function Chips<T extends string>({ value, options, onChange, label }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label: string }) {
  return (
    <div role="group" aria-label={label} className="flex flex-wrap gap-1.5">
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          aria-pressed={o.id === value}
          onClick={() => onChange(o.id)}
          className={cx(
            "focus-ring inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[12.5px] transition-colors",
            o.id === value ? "border-accent/40 bg-accent-soft text-accent" : "border-edge text-muted hover:bg-panel hover:text-ink",
          )}
        >
          {o.label}
          {/* The space keeps the name "All 3" for screen readers; the flex gap draws it. */}
          {o.count != null && <> <span className="tabular-nums opacity-70">{o.count}</span></>}
        </button>
      ))}
    </div>
  );
}

/** Radix refuses an item whose value is "" (a default such as «Auto»): every id goes in with a prefix. */
const item = (id: string | number) => `=${id}`;

/** One choice from a list, in the app's own menu (not the system's pop-up). */
/** `wide`: as wide as the form's fields and as tall as its inputs (a field in a form, not a control in a row). */
export function Select<T extends string | number>({ value, options, onChange, label, disabled, wide }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label: string; disabled?: boolean; wide?: boolean }) {
  return (
    <RadixSelect.Root
      value={item(value)}
      disabled={disabled}
      onValueChange={(v) => {
        const o = options.find((x) => item(x.id) === v);
        if (o) onChange(o.id);
      }}
    >
      <RadixSelect.Trigger
        aria-label={label}
        className={cx("focus-ring inline-flex items-center gap-2 rounded-button border border-edge bg-raised px-2.5 text-[13px] shadow-raised hover:bg-panel disabled:opacity-50", wide ? "h-9 w-full justify-between" : "h-8 max-w-[260px]")}
      >
        <span className="truncate">
          <RadixSelect.Value />
        </span>
        <RadixSelect.Icon className="ml-auto text-faint">
          <ChevronDown size={14} />
        </RadixSelect.Icon>
      </RadixSelect.Trigger>
      <RadixSelect.Portal>
        <RadixSelect.Content position="popper" sideOffset={4} className={cx(menuContent, "max-h-[min(360px,var(--radix-select-content-available-height))]")}>
          <RadixSelect.Viewport>
            {options.map((o) => (
              <RadixSelect.Item key={String(o.id)} value={item(o.id)} className={cx(menuItem, "relative pr-7")}>
                <RadixSelect.ItemText>{o.label}</RadixSelect.ItemText>
                <RadixSelect.ItemIndicator className="absolute right-2 text-accent">
                  <Check size={14} />
                </RadixSelect.ItemIndicator>
              </RadixSelect.Item>
            ))}
          </RadixSelect.Viewport>
        </RadixSelect.Content>
      </RadixSelect.Portal>
    </RadixSelect.Root>
  );
}

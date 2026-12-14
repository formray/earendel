import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cx } from "./cx";
import { Tip } from "./Tip";

export type ButtonVariant = "plain" | "primary" | "danger" | "quiet";

/**
 * The app's button. `primary` is the one action a view asks for, `plain` the others, `quiet` an action
 * that should not draw the eye, `danger` an action that removes something. `size`: md (default), sm in
 * dense rows, xs inside a line of text or a panel's toolbar. Size comes only from `size`, never from
 * `className` (two heights in one class list fight).
 */
export function Button({ variant = "plain", size = "md", className, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: ButtonVariant; size?: "xs" | "sm" | "md" }) {
  return (
    <button
      type="button"
      {...p}
      className={cx(
        "focus-ring inline-flex shrink-0 items-center justify-center gap-1.5 rounded-button font-medium whitespace-nowrap transition-[color,background-color,border-color,filter,scale] disabled:cursor-default disabled:opacity-45",
        size === "md" && "h-8 px-3 text-[13px]",
        size === "sm" && "h-7 px-2.5 text-[12.5px]",
        size === "xs" && "h-6 px-2 text-[12px]",
        variant === "primary" && "bg-fill text-on-fill shadow-raised hover:brightness-[1.06] active:brightness-95",
        variant === "danger" && "bg-bad text-on-bad shadow-raised hover:brightness-[1.06] active:brightness-95",
        variant === "plain" && "border border-edge bg-raised shadow-raised hover:bg-panel",
        variant === "quiet" && "text-muted hover:bg-panel hover:text-ink",
        className,
      )}
    />
  );
}

/** A button with only an icon: its label is the accessible name and the tooltip. */
export function IconButton({ label, className, children, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string; children: ReactNode }) {
  return (
    <Tip text={label}>
      <button
        type="button"
        aria-label={label}
        {...p}
        className={cx("focus-ring inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-button text-muted transition-[color,background-color,scale] hover:bg-panel hover:text-ink disabled:opacity-40", className)}
      >
        {children}
      </button>
    </Tip>
  );
}

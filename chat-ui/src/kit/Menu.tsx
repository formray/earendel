import type { ReactNode } from "react";
import { DropdownMenu } from "radix-ui";
import { cx } from "./cx";

// A menu never covers its trigger: it opens above or below with no more height than the room there (Radix gives a
// dropdown its available height, in the window's pixels, so divided by the interface scale), and scrolls inside.
export const menuContent =
  "z-50 min-w-[200px] max-h-[calc(var(--radix-dropdown-menu-content-available-height)/var(--ui-scale,1))] overflow-y-auto animate-pop-in rounded-menu border border-line bg-raised p-1 text-[13px] shadow-pop";

/**
 * An item is chosen only by a click that starts on it. Radix also chooses an item on a release that started elsewhere
 * (press on the button, drag, release), so where the menu opened over its own button the release of the click that
 * opened it chose the item under the cursor (Giuseppe, 2026-12-04: the model menu closed at once and «Arc Heavy» was
 * picked). One listener for every menu, dropdown or context menu, in capture: a release on an item whose press began
 * outside it is marked handled, and Radix's own handler then leaves it alone.
 */
let pressedOn: EventTarget | null = null;
function guardMenuRelease() {
  const w = typeof window === "undefined" ? null : (window as { earendelMenuGuard?: boolean });
  if (!w || w.earendelMenuGuard) return;
  w.earendelMenuGuard = true;
  window.addEventListener("pointerdown", (e) => void (pressedOn = e.target), true);
  window.addEventListener("pointerup", (e) => {
    const item = e.target instanceof Element ? e.target.closest('[role^="menuitem"]') : null;
    if (item && !(pressedOn instanceof Node && item.contains(pressedOn))) e.preventDefault();
  }, true);
}
guardMenuRelease();
export const menuItem =
  "flex cursor-default select-none items-center gap-2 rounded-control px-2 py-1.5 outline-none data-[highlighted]:bg-panel data-[disabled]:opacity-45";

/** A menu opened from `trigger` (a button: Radix passes it the open state and keys). */
export function Menu({ trigger, children, align = "start", label }: { trigger: ReactNode; children: ReactNode; align?: "start" | "end"; label?: string }) {
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>{trigger}</DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align={align} sideOffset={4} aria-label={label} className={menuContent}>
          {children}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export function MenuItem({ children, onSelect, danger, disabled, shortcut }: { children: ReactNode; onSelect?: () => void; danger?: boolean; disabled?: boolean; shortcut?: string }) {
  return (
    <DropdownMenu.Item className={cx(menuItem, danger && "text-bad")} onSelect={onSelect} disabled={disabled}>
      {children}
      {shortcut && <span className="ml-auto pl-4 text-[12px] text-faint">{shortcut}</span>}
    </DropdownMenu.Item>
  );
}

export function MenuSeparator() {
  return <DropdownMenu.Separator className="-mx-1 my-1 h-px bg-line" />;
}

/** A plain heading over a group of items. */
export function MenuLabel({ children }: { children: ReactNode }) {
  return <DropdownMenu.Label className="px-2 pt-1.5 pb-1 text-[12px] font-medium text-faint">{children}</DropdownMenu.Label>;
}

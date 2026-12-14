import type { ReactNode } from "react";
import { Tooltip } from "radix-ui";

/** A short label shown on hover or keyboard focus (the app's single Tooltip.Provider is in App.tsx). */
export function Tip({ text, children }: { text: ReactNode; children: ReactNode }) {
  return (
    <Tooltip.Root delayDuration={450}>
      <Tooltip.Trigger asChild>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content sideOffset={5} className="z-[80] max-w-xs animate-fade-in rounded-control bg-ink px-2 py-1 text-[12px] text-bg shadow-pop">
          {text}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

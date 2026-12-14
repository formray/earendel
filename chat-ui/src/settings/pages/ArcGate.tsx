import type { ReactNode } from "react";
import { useT } from "@/i18n/i18n";
import { Notice } from "@/kit";
import { useArc, type ArcSettings, type HeldChange } from "../arc";
import { HostMissing } from "../controls";

type Save = (patch: Partial<ArcSettings>) => Promise<string | null>;
/** Changes the host holds for the app's yes, and the app's confirmation of one. */
export type Held = { held: HeldChange[]; confirm: (id: string) => Promise<string | null> };

/** Arc's settings for a page: drawn when the host gives them, said plainly when it cannot. */
export function ArcGate({ children }: { children: (arc: ArcSettings, save: Save, held: Held) => ReactNode }) {
  const t = useT();
  const arc = useArc();
  if (arc.loading) return null;
  if (arc.missing) return <HostMissing what={t("Arc’s settings")} />;
  if (arc.error || !arc.data) return <Notice tone="warn">{arc.error ?? t("Arc’s settings could not be read.")}</Notice>;
  return <>{children(arc.data, arc.save, { held: arc.held, confirm: arc.confirmHeld })}</>;
}

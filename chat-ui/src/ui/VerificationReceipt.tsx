import { msg, useLang, useT } from "@/i18n/i18n";
import { Badge, Spinner } from "@/kit";
import type { Verification } from "@/workspace/api";
import { when } from "./common";

export const verificationLabel = {
  running: msg("Checking the files locally…"),
  passed: msg("Local file check passed"),
  failed: msg("Local file check failed"),
  interrupted: msg("Local file check interrupted"),
  stale: msg("Files changed since the check"),
  unsupported: msg("Local check unavailable"),
};

/** Separate from an agent's review or the decision to write files.
 * History has only the receipt. Details stay in the originating assignment. */
export function VerificationReceipt({ check, details }: { check: Verification; details?: string }) {
  const t = useT();
  const lang = useLang();
  const { status, exit_code, checked_at } = check;
  const tone = status === "running" ? "accent" : status === "passed" ? "ok" : status === "failed" ? "bad" : "warn";
  const profiles = details?.split(" · ").map(profile => {
    if (profile === "WebKit") return t("HTML load in WebKit");
    if (profile === "python_check") return t("Python syntax");
    if (profile === "node_check") return t("JavaScript syntax");
    if (profile === "JSON") return t("JSON parsing");
    return profile;
  }).join(" · ");
  return <div className="mt-2 space-y-1 text-[12px]">
    <div role="status" className="flex flex-wrap items-center gap-2">
      <Badge tone={tone}>{status === "running" && <Spinner />}{t(verificationLabel[status])}</Badge>
      {checked_at > 0 && <span className="text-muted">{when(checked_at, lang)}</span>}
      {exit_code != null && <span className="text-muted">{t("Exit code {code}", { code: exit_code })}</span>}
    </div>
    {status === "passed" && <p className="text-muted">{t("You still need to test the behavior.")}</p>}
    {status === "unsupported" && <p className="text-muted">{t("Check these files manually.")}</p>}
    {status === "stale" && <p className="text-muted">{t("Check the current files again before relying on this result.")}</p>}
    {profiles?.trim() && <p dir="auto" className="max-h-40 overflow-auto whitespace-pre-wrap select-text wrap-anywhere">{profiles}</p>}
  </div>;
}

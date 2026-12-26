import { useState } from "react";
import { ChevronRight, FilePlus2, FilePenLine } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Badge, Button } from "@/kit";
import type { Agent, FileCheck, Proposal, Reviewer } from "@/workspace/api";
import { VerificationReceipt } from "./VerificationReceipt";

export type Decision = Reviewer | "apply" | "undo";

type Props = {
  proposal: Proposal;
  planned?: string;
  check?: FileCheck;
  awaitingCheck?: boolean;
  reviewing?: boolean;
  caution?: boolean;
  busy: boolean;
  reviewed: Agent[];
  decide: (action: Decision) => Promise<void>;
};

function Compare({ file }: { file: Proposal["files"][number] }) {
  const t = useT();
  const added = file.before === null;
  const Icon = added ? FilePlus2 : FilePenLine;
  return <details className="group rounded-control border border-edge">
    <summary className="focus-ring flex cursor-pointer list-none items-center gap-2 px-2.5 py-1.5 [&::-webkit-details-marker]:hidden">
      <ChevronRight className="shrink-0 group-open:rotate-90" size={14} aria-hidden />
      <Icon className="shrink-0 text-muted" size={15} aria-hidden />
      <bdi className="font-mono text-[12px]">{file.path}</bdi>
      <span className="ml-auto shrink-0 text-[12px] text-muted">{added ? t("New file") : t("Modified file")}</span>
    </summary>
    <div className="max-h-72 overflow-auto border-t border-edge p-2.5 text-[12px] select-text">
      {!added && <>
        <p className="mb-1 font-medium text-muted">{t("Before")}</p>
        <pre dir="ltr" className="mb-2 whitespace-pre-wrap">{file.before}</pre>
      </>}
      <p className="mb-1 font-medium text-accent">{t("Proposed contents")}</p>
      <pre dir="ltr" className="whitespace-pre-wrap">{file.after}</pre>
    </div>
  </details>;
}

export function ChangeProposal({ proposal, planned, check, awaitingCheck, reviewing, caution, busy, reviewed, decide }: Props) {
  const t = useT();
  const [confirm, setConfirm] = useState<Exclude<Decision, "apply"> | null>(null);
  const pending = proposal.state === "pending";
  const applied = proposal.state === "applied";
  const label = pending ? t("Apply to project") : t("Undo changes");
  const reviewer = confirm === "claude" ? "Claude Code" : confirm === "grok" ? "Grok" : null;
  const ask = confirm && (confirm === "undo" ? applied : pending && !reviewed.includes(confirm));

  return <section className="space-y-2 border-t border-edge pt-3">
    <div className="flex flex-wrap items-center gap-2">
      <h3 className="font-medium">{t("Proposed changes")}</h3>
      {awaitingCheck ? <span role="status" className="text-muted">{t("Files applied. Loading the local check…")}</span>
        : <Badge tone={applied ? "ok" : "plain"}>{pending ? reviewing ? t("In progress") : t("Awaiting your decision") : applied ? t("Changes applied") : t("Undone")}</Badge>}
    </div>
    {proposal.files.map(file => <Compare key={file.path} file={file} />)}
    {applied && check && <VerificationReceipt check={check} details={check.details} />}
    {pending && !busy && planned && <p className="text-muted">{t("No review from {agent} yet. Start it here to continue.", { agent: planned })}</p>}
    {pending && !reviewing && !ask && <>
      {caution && <p className="font-medium text-warn">{t("The review left concerns. Read the report before applying these changes.")}</p>}
      <p className="text-[12px] text-muted">{t("Applying writes these files and checks an isolated copy on this Mac. You can undo while the files stay unchanged.")}</p>
    </>}
    {(pending || applied) && <div className="flex flex-wrap items-center gap-2">
      {ask ? <>
        <p className="w-full">{reviewer
          ? t("Send this task, the proposed copy and the original versions of edited files to {agent} in the cloud using your account?", { agent: reviewer })
          : t("Restore the earlier files and remove files added by this proposal?")}</p>
        <Button size="sm" disabled={busy} onClick={() => setConfirm(null)}>{t("Cancel")}</Button>
        <Button size="sm" variant="primary" disabled={busy} onClick={() => { setConfirm(null); void decide(confirm); }}>
          {reviewer ? t("Send to {agent}", { agent: reviewer }) : t("Confirm undo")}
        </Button>
      </> : <>
        {pending && !reviewing && <>
          {!reviewed.includes("claude") && <Button variant={reviewed.length ? "quiet" : "plain"} size="sm" disabled={busy} onClick={() => setConfirm("claude")}>{t("Review with {agent}", { agent: "Claude Code" })}</Button>}
          {!reviewed.includes("grok") && <Button variant={reviewed.length ? "quiet" : "plain"} size="sm" disabled={busy} onClick={() => setConfirm("grok")}>{t("Review with {agent}", { agent: "Grok" })}</Button>}
        </>}
        <Button className="ml-auto" size="sm" variant={pending ? "primary" : "quiet"} disabled={busy} onClick={() => pending ? void decide("apply") : setConfirm("undo")}>{label}</Button>
      </>}
    </div>}
  </section>;
}

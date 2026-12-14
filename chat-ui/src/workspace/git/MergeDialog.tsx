import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, Notice } from "@/kit";
import { conflictPaths, gitCode, gitErrorText } from "./branch";
import { merge } from "./store";

/**
 * «Merge into main» (Earendel's own; Hermes has no merge): the lane's committed work into the branch
 * of the folder it came from, offline, never forced. A refusal touches nothing and says why; a
 * conflict lists the files changed on both sides. The lane and its branch stay either way.
 */
export function MergeDialog({ project, branch, target, onClose, onMerged }: { project: string; branch: string | null; target: string | null; onClose: () => void; onMerged?: (into: string | null) => void }) {
  const t = useT();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [paths, setPaths] = useState<string[]>([]);
  const [done, setDone] = useState<string | null>(null);

  const submit = async () => {
    setPending(true);
    setError(null);
    setPaths([]);
    try {
      const result = await merge(project);
      setDone(result.branch ?? "");
      onMerged?.(result.branch ?? null);
    } catch (e) {
      setError(gitErrorText(e, t, t("Could not merge.")));
      if (gitCode(e) === "merge_conflict") setPaths(conflictPaths(e));
    } finally {
      setPending(false);
    }
  };

  return (
    <Dialog
      title={t("Merge into main")}
      description={
        done !== null
          ? t("Merged into {branch}. The worktree and its branch stay until you remove them.", { branch: done || t("the main branch") })
          : t("Brings the committed work of {branch} into {target}, on this Mac. Nothing is forced: on a conflict it stops and shows the files.", {
              branch: branch ?? t("this worktree"),
              target: target ?? t("the main branch"),
            })
      }
      onClose={() => !pending && onClose()}
      footer={
        done !== null ? (
          <Button variant="primary" onClick={onClose}>
            {t("Done")}
          </Button>
        ) : (
          <>
            <Button variant="quiet" disabled={pending} onClick={onClose}>
              {t("Cancel")}
            </Button>
            <Button variant="primary" disabled={pending} onClick={() => void submit()}>
              {t("Merge")}
            </Button>
          </>
        )
      }
    >
      {error && <Notice>{error}</Notice>}
      {paths.length > 0 && (
        <ul data-slot="merge-conflicts" className="mt-2 max-h-40 overflow-auto rounded-button border border-line px-3 py-2 font-mono text-[12px] text-ink">
          {paths.map((p) => (
            <li key={p} className="truncate" title={p}>
              {p}
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

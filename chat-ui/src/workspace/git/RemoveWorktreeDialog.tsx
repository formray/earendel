// Ported from Hermes Agent (MIT, Nous Research), apps/desktop/src/app/chat/sidebar/projects/entered-content.tsx (remove worktree flow).
import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, Notice } from "@/kit";
import { gitCode, gitErrorText } from "./branch";
import { removeLane } from "./store";

/**
 * «Remove worktree» on a lane: remove it from git (its folder goes, its branch stays) or only hide the
 * lane and leave it on disk. When git refuses because the lane has uncommitted changes, a second
 * question offers to force the removal (those changes are lost) or, again, to hide the lane.
 */
export function RemoveWorktreeDialog({ project, onHide, onRemoved, onClose }: { project: string; onHide: () => void; onRemoved?: () => void; onClose: () => void }) {
  const t = useT();
  const [dirty, setDirty] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const close = () => {
    if (!pending) onClose();
  };

  const remove = async (force: boolean) => {
    setPending(true);
    setError(null);
    try {
      await removeLane(project, force);
      onRemoved?.();
      onClose();
    } catch (e) {
      if (!force && gitCode(e) === "worktree_dirty") setDirty(true);
      else setError(gitErrorText(e, t, t("Could not remove the worktree.")));
    } finally {
      setPending(false);
    }
  };

  const hide = () => {
    onHide();
    onClose();
  };

  return (
    <Dialog
      title={t("Remove worktree")}
      description={
        dirty
          ? t("This worktree has uncommitted changes. Force-remove it (discards those changes), or just hide the lane and keep it on disk.")
          : t("Remove it from git (deletes the worktree directory; the branch stays), or just hide the lane from the sidebar and leave the worktree on disk.")
      }
      onClose={close}
      footer={
        <>
          <Button variant="quiet" disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button disabled={pending} onClick={hide}>
            {t("Hide lane")}
          </Button>
          <Button variant="danger" disabled={pending} onClick={() => void remove(dirty)}>
            {dirty ? t("Force remove") : t("Remove")}
          </Button>
        </>
      }
    >
      {error && <Notice>{error}</Notice>}
    </Dialog>
  );
}

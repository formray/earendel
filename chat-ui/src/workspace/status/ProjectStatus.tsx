import { useEffect, useState } from "react";
import { Folder } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { onCommand, runCommand } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { MenuItem, menuContent, Tip } from "@/kit";
import { jobUndo } from "../api";
import type { UndoSource } from "../undo/source";
import { UndoDialog } from "../undo/UndoDialog";
import { useShownProject } from "./useShownProject";

/**
 * The status bar's project (WorkspaceViews.swift's folder and name): the shown chat's project; its
 * menu undoes Arc's last job there or opens the Projects page. `undo-job` opens the same review: of the job it names (a job card's
 * «Review or undo…»), else of the chat's newest (an answer's link). Nothing shown while the chat has no project.
 */
export function ProjectStatus() {
  const t = useT();
  const { name, job } = useShownProject();
  const [undoing, setUndoing] = useState<UndoSource | null>(null);
  useEffect(
    () =>
      onCommand("undo-job", (named) => {
        const id = named || job?.id;
        if (!id) return false;
        const state = useStore.getState();
        const target = named ? state.conv?.jobs[id] ?? state.app.jobs[id] : job;
        setUndoing((current) => current ?? jobUndo(id, target?.project_dir, named));
      }),
    [job],
  );
  const label = t("Chat’s project: undo Arc’s last job");
  return (
    <>
      {name && (
        <DropdownMenu.Root>
          <Tip text={label}>
            <DropdownMenu.Trigger asChild>
              <button type="button" aria-label={`${name}. ${label}`} className="flex h-5 min-w-0 items-center gap-1 rounded px-1.5 hover:bg-panel">
                <Folder aria-hidden size={12} className="shrink-0" />
                <span className="truncate">{name}</span>
              </button>
            </DropdownMenu.Trigger>
          </Tip>
          <DropdownMenu.Portal>
            <DropdownMenu.Content side="top" align="start" sideOffset={6} aria-label={label} className={menuContent}>
              <MenuItem disabled={!job || undoing !== null} onSelect={() => job && setUndoing(jobUndo(job.id, job.project_dir))}>
                {t("Undo this job…")}
              </MenuItem>
              <MenuItem onSelect={() => runCommand("open-page", "projects")}>{t("Open Projects")}</MenuItem>
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      )}
      {undoing && <UndoDialog source={undoing} onClose={() => setUndoing(null)} />}
    </>
  );
}

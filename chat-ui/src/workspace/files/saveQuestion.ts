type T = (text: string, vars?: Record<string, string | number>) => string;

/** The answers to «Save the changes to …?»: Save, Don't Save, or Cancel (Escape too). */
export type SaveChoice = "save" | "discard" | "cancel";

/**
 * The question before an edited file leaves Files or the app quits (CodeEditor.swift leaveAlert and
 * quitAlert). At quit, `running` (work anywhere, as the shell tells it) adds that quitting stops it.
 * `locked` is why the file cannot be saved now; at quit Arc's work is not a reason, because Save stops
 * it first.
 */
export function saveQuestion(t: T, name: string, { quitting, running = false, arcWorking, locked }: { quitting: boolean; running?: boolean; arcWorking: boolean; locked: string | null }) {
  const title = t("Save the changes to “{name}”?", { name });
  const lines = [t("If you do not save, the changes are lost.")];
  if (quitting && running) lines.push(t("Arc is still working. If you quit Earendel, the work in progress stops."));
  let canSave = true;
  if (quitting && arcWorking) lines.push(t("Save stops Arc in this project first. If the work does not stop, the file stays open."));
  else if (locked) {
    lines.push(locked);
    canSave = false;
  }
  return { title, text: lines.join("\n\n"), canSave };
}

/** Save at quit: with Arc working in the project it is stopped first; true when the edit is on disk. */
export async function saveAtQuit(arcWorking: boolean, stopArc: () => Promise<unknown>, save: () => Promise<boolean>): Promise<boolean> {
  if (arcWorking) {
    try {
      await stopArc();
    } catch {
      return false;
    }
  }
  return save();
}

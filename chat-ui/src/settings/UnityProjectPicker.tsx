import { useState } from "react";
import { AlertDialog } from "radix-ui";
import { useT } from "@/i18n/i18n";
import { Button, Select } from "@/kit";
import { projectTitle, type UnityProject } from "./connectors";
import { shellCall } from "./shell";

const OTHER = "";

/** Which Unity project gets the connector (today's pickProject): the Hub's projects, or another folder. */
export function UnityProjectPicker({ projects, onChoose, onClose }: { projects: UnityProject[]; onChoose: (path: string) => void; onClose: () => void }) {
  const t = useT();
  const [choice, setChoice] = useState(projects[0]?.path ?? OTHER);
  const [typed, setTyped] = useState("");
  const pick = shellCall("pickFiles");
  const go = async () => {
    if (choice !== OTHER) return onChoose(choice);
    if (!pick) return typed.trim() && onChoose(typed.trim());
    const [folder] = await pick({ directory: true, title: t("Choose the project") });
    if (folder) onChoose(folder);
    else onClose();
  };
  return (
    <AlertDialog.Root open onOpenChange={(o) => !o && onClose()}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className="fixed inset-0 z-[60] bg-black/30" />
        <AlertDialog.Content className="fixed top-1/2 left-1/2 z-[61] w-[min(440px,calc(92vw/var(--ui-scale,1)))] -translate-x-1/2 -translate-y-1/2 rounded-2xl border border-line bg-raised p-5 shadow-2xl outline-none">
          <AlertDialog.Title className="text-[15px] font-semibold">{t("Which Unity project?")}</AlertDialog.Title>
          <AlertDialog.Description className="mt-2 text-[13px] leading-relaxed text-muted">
            {t("The connector is added to one project at a time: Earendel puts a line in its Packages/manifest.json, after making a copy of it.")}
          </AlertDialog.Description>
          <div className="mt-4 space-y-2">
            <Select label={t("Which Unity project?")} value={choice} onChange={setChoice} options={[...projects.map((p) => ({ id: p.path, label: projectTitle(p) })), { id: OTHER, label: t("Another folder…") }]} />
            {choice === OTHER && !pick && (
              <input
                value={typed}
                aria-label={t("The project’s folder")}
                placeholder="/Users/…/My Game"
                onChange={(e) => setTyped(e.target.value)}
                className="w-full rounded-md border border-edge bg-raised px-2 py-1 font-mono text-[12px] focus-visible:outline-2 focus-visible:outline-accent"
              />
            )}
          </div>
          <div className="mt-5 flex justify-end gap-2">
            <AlertDialog.Cancel asChild>
              <Button>{t("Cancel")}</Button>
            </AlertDialog.Cancel>
            <Button variant="primary" disabled={choice === OTHER && !pick && !typed.trim()} onClick={() => void go()}>
              {t("Continue")}
            </Button>
          </div>
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

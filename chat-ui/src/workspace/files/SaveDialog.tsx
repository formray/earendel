import { useT } from "@/i18n/i18n";
import { Button, Dialog } from "@/kit";
import type { SaveChoice } from "./saveQuestion";

/** «Save the changes to …?» with Don't Save, Cancel and Save, as today's sheet; Escape is Cancel. */
export function SaveDialog({ question, onAnswer }: { question: { title: string; text: string; canSave: boolean }; onAnswer: (choice: SaveChoice) => void }) {
  const t = useT();
  return (
    <Dialog
      title={question.title}
      description={<span className="whitespace-pre-line">{question.text}</span>}
      onClose={() => onAnswer("cancel")}
      footer={
        <>
          <Button variant="quiet" className="mr-auto" onClick={() => onAnswer("discard")}>
            {t("Don't Save")}
          </Button>
          <Button variant="quiet" onClick={() => onAnswer("cancel")}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={!question.canSave} onClick={() => onAnswer("save")}>
            {t("Save")}
          </Button>
        </>
      }
    />
  );
}

import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, Notice, TextArea } from "@/kit";
import { gitErrorText } from "./branch";
import { commit } from "./store";

/**
 * A local commit of the folder (Hermes commits from its review pane, which Earendel does not have yet):
 * the staged changes, or everything when nothing is staged. ⌘Return commits.
 */
export function CommitDialog({ project, onClose }: { project: string; onClose: () => void }) {
  const t = useT();
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ok = message.trim().length > 0 && !pending;

  const submit = async () => {
    if (!ok) return;
    setPending(true);
    setError(null);
    try {
      await commit(project, message.trim());
      onClose();
    } catch (e) {
      setError(gitErrorText(e, t, t("Could not commit.")));
    } finally {
      setPending(false);
    }
  };

  return (
    <Dialog
      title={t("Commit changes")}
      description={t("Commits the staged changes, or every change when nothing is staged.")}
      onClose={() => !pending && onClose()}
      footer={
        <>
          <Button variant="quiet" disabled={pending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={!ok} onClick={() => void submit()}>
            {t("Commit")}
          </Button>
        </>
      }
    >
      {error && <Notice>{error}</Notice>}
      <TextArea
        autoFocus
        value={message}
        disabled={pending}
        onChange={(e) => setMessage(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing) {
            e.preventDefault();
            void submit();
          }
        }}
        aria-label={t("Commit message")}
        placeholder={t("Commit message")}
        spellCheck
      />
    </Dialog>
  );
}

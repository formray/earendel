import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, TextArea } from "@/kit";

/**
 * «Analyze statically…» (DeveloperWindow.swift `copyStaticAnalysisRequest`): one feature and a question
 * about the sources, given back as the request to paste in the chat; the project is not started.
 */
export function AnalysisDialog({ project, onCopy, onClose }: { project: string; onCopy: (question: string) => void; onClose: () => void }) {
  const t = useT();
  const [question, setQuestion] = useState("");
  return (
    <Dialog
      width={520}
      title={t("Which feature do you want to analyze?")}
      description={t(
        "Describe a single feature of {id}. The request will be copied: paste it and send it in the chat to get an explanation with references and an exportable report. The project is not started.",
        { id: project },
      )}
      onClose={onClose}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" onClick={() => onCopy(question)}>
            {t("Copy request")}
          </Button>
        </>
      }
    >
      <TextArea
        autoFocus
        rows={3}
        aria-label={t("Question for the static analysis")}
        placeholder={t("Describe the feature and the question about the sources")}
        value={question}
        onChange={(e) => setQuestion(e.target.value)}
      />
    </Dialog>
  );
}

import { useState } from "react";
import { Globe, WrapText } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { api } from "@/state/store";
import { Button, cx, IconButton, Spinner } from "@/kit";
import { showHtml } from "../browser/delivered";
import { CodeEditor } from "../editor/CodeEditor";
import type { AttachmentDoc } from "./attachment";
import { Quiet } from "./FilePreview";

/** A chat file in the editor, read only (CodeEditor.swift `showAttachment`): its name, «Open in browser» for a page, wrap. */
export function AttachmentPreview({ doc }: { doc: AttachmentDoc }) {
  const t = useT();
  const [wrap, setWrap] = useState(false);
  if (doc.status === "loading") return <div className="flex h-full items-center justify-center text-muted"><Spinner /></div>;
  if (doc.status === "failed") return <Quiet text={t("This chat file cannot be opened: try again from its card.")} />;
  const status = t("Attachment, read only");
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2 text-small">
        <span className="min-w-0 truncate font-medium" title={doc.name}>{doc.name}</span>
        <span className="min-w-0 truncate text-muted" title={status}>· {status}</span>
        <span className="ml-auto" />
        {doc.html && (
          <Button variant="quiet" size="xs" onClick={() => showHtml(doc.text, doc.name, api().contentUrl(doc.id))}>
            <Globe size={12} />
            {t("Open in browser")}
          </Button>
        )}
        <IconButton label={t("Line wrap") + " (⌥⌘Z)"} aria-pressed={wrap} className={cx(wrap && "text-accent")} onClick={() => setWrap(!wrap)}>
          <WrapText size={14} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1">
        <CodeEditor docKey={`attachment:${doc.id}`} name={doc.name} text={doc.text} readOnly wrap={wrap} onEdit={() => undefined} onSave={() => undefined} onToggleWrap={() => setWrap((w) => !w)} />
      </div>
    </div>
  );
}

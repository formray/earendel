import { useEffect, useState } from "react";
import { MonitorPlay, X } from "lucide-react";
import { ApiError } from "@/api/client";
import { useLang, useT } from "@/i18n/i18n";
import { Button, IconButton, Spinner } from "@/kit";
import type { Artifact, ArtifactsApi } from "./api";
import { kindName, size } from "./model";

/** The text preview reads at most this much (ArtifactsPage.swift). */
const TEXT_LIMIT = 512 * 1024;

/** A delivered web page as a still picture: no script, no load of anything, no navigation. */
const STILL = `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:">`;

type Shown = { kind: "image"; url: string } | { kind: "pdf"; url: string } | { kind: "html"; text: string } | { kind: "text"; text: string };

/** The side panel: the file's bytes from the host, drawn by kind. Mounted once per file (keyed by its id). */
export function Preview({ row, host, onClose, onLive }: { row: Artifact; host: ArtifactsApi; onClose: () => void; onLive?: () => void }) {
  const t = useT();
  const lang = useLang();
  const [shown, setShown] = useState<Shown | null>(null);
  const [failed, setFailed] = useState<unknown>(null);

  useEffect(() => {
    let url = "";
    let live = true;
    host.content(row.id).then(
      async (blob) => {
        if (!live) return;
        if (row.preview === "image" || row.preview === "pdf") {
          url = URL.createObjectURL(blob);
          setShown(row.preview === "image" ? { kind: "image", url } : { kind: "pdf", url });
        } else {
          const text = await blob.slice(0, TEXT_LIMIT).text();
          if (live) setShown(row.preview === "html" ? { kind: "html", text } : { kind: "text", text });
        }
      },
      (e) => live && setFailed(e),
    );
    return () => {
      live = false;
      if (url) URL.revokeObjectURL(url);
    };
  }, [host, row.id, row.preview]);

  return (
    <aside aria-label={t("Preview")} className="flex w-[min(440px,42%)] shrink-0 flex-col border-l border-line bg-panel">
      <div className="flex items-start gap-2 border-b border-line px-4 py-3">
        <div className="min-w-0 flex-1">
          <p className="truncate text-[13.5px] font-semibold">{row.name}</p>
          <p className="truncate text-[11.5px] text-faint" title={row.path}>
            {[kindName(lang, row.kind), size(lang, row.size), row.path].join(" · ")}
          </p>
        </div>
        <IconButton label={t("Close the preview")} onClick={onClose}>
          <X size={16} />
        </IconButton>
      </div>
      {row.kind === "web" && onLive && (
        <div className="border-b border-line px-4 py-2">
          <Button onClick={onLive}>
            <MonitorPlay size={14} />
            {t("Live preview, with the console")}
          </Button>
        </div>
      )}
      <div className="min-h-0 flex-1 overflow-auto">
        {failed ? (
          <p className="p-4 text-[13px] text-muted">{failed instanceof ApiError && failed.status === 404 ? t("The file is no longer where Arc delivered it.") : t("The preview is not available.")}</p>
        ) : !shown ? (
          <p className="appear-late flex items-center gap-2 p-4 text-[13px] text-muted">
            <Spinner />
            {t("Loading the preview…")}
          </p>
        ) : shown.kind === "image" ? (
          <img src={shown.url} alt={t("Image {name}", { name: row.name })} className="m-auto block max-h-full max-w-full object-contain p-4" />
        ) : shown.kind === "pdf" ? (
          <iframe title={t("PDF {name}", { name: row.name })} src={shown.url} className="h-full w-full bg-white" />
        ) : shown.kind === "html" ? (
          <iframe title={t("Still preview of {name}", { name: row.name })} sandbox="" srcDoc={STILL + shown.text} className="h-full w-full bg-white" />
        ) : (
          <pre aria-label={t("Text of {name}", { name: row.name })} className="p-4 font-mono text-[12px] leading-relaxed break-words whitespace-pre-wrap">
            {shown.text}
          </pre>
        )}
      </div>
    </aside>
  );
}

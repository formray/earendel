import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { IconButton, Spinner } from "@/kit";
import { api } from "@/state/store";
import { observeFile } from "./fileObservation";

type PdfPage = { ok: true; page: number; pages: number; png: string } | { ok: false };

/** WKWebView fired load on blank PDF frames both for the host URL and for
 * a blob. Ask the authenticated local host to render one page using PDFKit. */
export function NativePdfPreview({ id, name, message }: { id: string; name: string; message?: string }) {
  const t = useT();
  const [page, setPage] = useState(1);
  const [pages, setPages] = useState(0);
  const [src, setSrc] = useState<string | null>(null);
  const reported = useRef(new Set<string>());
  // Count one opening, not one per page. A later page may still fail.
  const report = useCallback((outcome: "loaded" | "error") => {
    if (!message || reported.current.has(outcome)) return;
    reported.current.add(outcome);
    observeFile({ id: message, attachment_id: id }, { kind: "reopen", outcome });
  }, [message, id]);
  const fail = useCallback(() => {
    setSrc("");
    report("error");
  }, [report]);
  useEffect(() => {
    let active = true;
    void api().host().request<PdfPage>("POST", "/preview/pdf", { id, page }).then((reply) => {
      if (!active) return;
      if (reply?.ok !== true || reply.page !== page || !Number.isSafeInteger(reply.pages) || reply.pages < page
        || typeof reply.png !== "string" || !reply.png.startsWith("iVBORw0KGgo")) {
        fail();
        return;
      }
      setPages(reply.pages);
      setSrc("data:image/png;base64," + reply.png);
    }, () => { if (active) fail(); });
    return () => { active = false; };
  }, [id, page, fail]);
  const change = (next: number) => {
    if (src === null || next < 1 || next > pages) return;
    setSrc(null);
    setPage(next);
  };
  return (
    <div className="flex h-full flex-col">
      {pages > 1 && (
        <div className="flex shrink-0 items-center justify-center gap-3 border-b border-line bg-raised px-3 py-1.5">
          <IconButton label={t("Previous page")} disabled={page === 1 || src === null} onClick={() => change(page - 1)}><ChevronLeft size={16} /></IconButton>
          <span aria-live="polite" className="text-[13px] tabular-nums">{t("Page {page} of {total}", { page, total: pages })}</span>
          <IconButton label={t("Next page")} disabled={page === pages || src === null} onClick={() => change(page + 1)}><ChevronRight size={16} /></IconButton>
        </div>
      )}
      <div key={page} className="focus-ring min-h-0 flex-1 overflow-auto p-4" tabIndex={0} role="region" aria-label={t("Preview of the file")} aria-busy={src === null}>
        {src === null ? (
          <p role="status" className="flex items-center gap-2 text-[13px] text-muted"><Spinner />{t("Loading the preview…")}</p>
        ) : !src ? (
          <p role="alert" className="text-[13px] text-warn">{t("The preview is not available.")}</p>
        ) : (
          <img
            src={src}
            className="mx-auto block h-auto w-full max-w-[1024px] bg-white shadow-raised"
            alt={t("{name}, page {page} of {total}", { name, page, total: pages })}
            onLoad={() => report("loaded")}
            onError={fail}
          />
        )}
      </div>
    </div>
  );
}

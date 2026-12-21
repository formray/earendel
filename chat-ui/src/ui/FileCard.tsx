import { useEffect, useId, useState } from "react";
import { Dialog } from "radix-ui";
import { Download, ExternalLink, FileArchive, FileCode, FileImage, FileText, FileVideo, Music, Save, X } from "lucide-react";
import type { AttachmentRef } from "@/contract";
import { runCommand, shell } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { api, lookupAttachment, toast, useStore } from "@/state/store";
import { bytes, Button, cx, IconButton } from "./common";

type Ref = Pick<AttachmentRef, "attachment_id" | "name" | "media_type" | "size">;

export function useAttachmentRef(id: string, given?: Ref): Ref | undefined {
  const a = useStore((s) => s.attachments[id]);
  useEffect(() => {
    if (!given && !a) lookupAttachment(id);
  }, [id, given, a]);
  if (a) return { attachment_id: a.id, name: a.name, media_type: a.media_type, size: a.size };
  return given;
}

function FileIcon({ media, name }: { media: string; name: string }) {
  const props = { size: 18, className: "shrink-0 text-accent" };
  if (media.startsWith("image/")) return <FileImage {...props} />;
  if (media.startsWith("video/")) return <FileVideo {...props} />;
  if (media.startsWith("audio/")) return <Music {...props} />;
  if (/zip|tar|gzip|compressed/.test(media) || /\.(zip|tgz|gz)$/i.test(name)) return <FileArchive {...props} />;
  if (/json|javascript|typescript|x-python|x-rust|html|css|xml/.test(media)) return <FileCode {...props} />;
  return <FileText {...props} />;
}

/** What the host can show inline (served sandboxed, §3.3). */
export const previewable = (m: string) =>
  m.startsWith("image/") || m.startsWith("video/") || m.startsWith("audio/") || m === "application/pdf" || m.startsWith("text/") || /json|xml|javascript/.test(m);

function SaveAs({ id, description, className }: { id: string; description?: string; className?: string }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const save = shell()?.saveAttachment;
  if (!save) return null;
  const choose = async () => {
    setBusy(true);
    try {
      const result = await save(id);
      if (result === "saved") toast(t("Saved."));
      if (result === "exists") toast(t("A file with this name already exists. Choose another name."));
    } catch {
      toast(t("Could not save the file."));
    } finally {
      setBusy(false);
    }
  };
  return (
    <IconButton label={t("Save As…")} aria-describedby={description} className={className} disabled={busy} onClick={choose}>
      <Save size={14} />
    </IconButton>
  );
}

/** A file in the conversation: name, size, Open (inline), Download and native Save As. */
export function FileCard({ id, given, compact, provisional }: { id: string; given?: Ref; compact?: boolean; provisional?: boolean }) {
  const t = useT();
  const ref = useAttachmentRef(id, given);
  const [open, setOpen] = useState(false);
  const [thumbFailed, setThumbFailed] = useState(false);
  const noticeId = useId();
  if (!ref) return <div className="my-1 h-11 w-64 animate-pulse rounded-lg bg-panel" />;
  const description = provisional ? noticeId : undefined;
  const notice = provisional && (
    <p id={noticeId} role="status" className="mt-0.5 max-w-72 text-[11.5px] leading-snug text-muted">
      {t("This file may change until Arc finishes replying.")}
    </p>
  );
  const download = api().contentUrl(id, true);
  // The side panel shows a document or a page when it can (6c's `open-attachment`, N7.3); else the preview here.
  const show = () => {
    if (!runCommand("open-attachment", id)) setOpen(true);
  };
  // A picture shows itself (the page and the host share the cookie, §2.1); the plain card if it cannot load.
  if (ref.media_type.startsWith("image/") && !thumbFailed)
    return (
      <div className="group/file relative my-1 inline-block max-w-full align-top">
        <button type="button" onClick={() => setOpen(true)} title={ref.name} aria-label={t("Open {name}", { name: ref.name })} aria-describedby={description} className="block overflow-hidden rounded-lg border border-edge bg-panel">
          <img src={api().contentUrl(id)} alt={ref.name} loading="lazy" onError={() => setThumbFailed(true)} className={cx("block w-auto max-w-72 object-cover", compact ? "max-h-32" : "max-h-60")} />
        </button>
        <a
          href={download}
          download={ref.name}
          aria-label={t("Download {name}", { name: ref.name })}
          aria-describedby={description}
          className="absolute top-1.5 right-1.5 inline-flex h-7 w-7 items-center justify-center rounded-md bg-raised/90 text-muted opacity-0 shadow-sm group-hover/file:opacity-100 hover:text-ink focus-visible:opacity-100"
        >
          <Download size={14} />
        </a>
        <SaveAs id={id} description={description} className="absolute top-1.5 right-10 bg-raised/90 opacity-0 shadow-sm group-hover/file:opacity-100 focus-visible:opacity-100" />
        {notice}
        {open && <Preview refd={ref} onClose={() => setOpen(false)} />}
      </div>
    );
  return (
    <div className={cx("group/file my-1 inline-flex max-w-full items-center gap-2.5 rounded-lg border border-line bg-raised py-1.5 pr-1.5 pl-2.5", compact && "py-1")}>
      <FileIcon media={ref.media_type} name={ref.name} />
      <div className="min-w-0">
        <button
          type="button"
          className="block max-w-full text-left"
          onClick={() => (previewable(ref.media_type) ? show() : window.open(download, "_self"))}
          title={ref.name}
          aria-describedby={description}
        >
          <div className="truncate text-[13px] font-medium">{ref.name}</div>
          <div className="text-[11.5px] text-faint">{bytes(ref.size)}</div>
        </button>
        {notice}
      </div>
      <div className="ml-1 flex shrink-0 items-center">
        {previewable(ref.media_type) && (
          <IconButton label={t("Open")} onClick={show}>
            <ExternalLink size={14} />
          </IconButton>
        )}
        <a
          href={download}
          download={ref.name}
          aria-label={t("Download")}
          aria-describedby={description}
          className="inline-flex h-7 items-center gap-1 rounded-md px-2 text-[12.5px] text-muted hover:bg-panel hover:text-ink"
        >
          <Download size={14} />
          {t("Download")}
        </a>
        <SaveAs id={id} description={description} />
      </div>
      {open && <Preview refd={ref} onClose={() => setOpen(false)} />}
    </div>
  );
}

/** A file's preview by id (an answer's `[n]`, 1.42.0): the side panel when it can, else this window, as a file card opens. */
export function AttachmentPreview({ id, onClose }: { id: string; onClose: () => void }) {
  const ref = useAttachmentRef(id);
  return ref ? <Preview refd={ref} onClose={onClose} /> : null;
}

function Preview({ refd, onClose }: { refd: Ref; onClose: () => void }) {
  const t = useT();
  const url = api().contentUrl(refd.attachment_id);
  const m = refd.media_type;
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/40" />
        <Dialog.Content className="fixed inset-6 z-[41] flex flex-col overflow-hidden rounded-xl border border-line bg-raised shadow-2xl outline-none">
          <div className="flex items-center gap-2 border-b border-line px-4 py-2">
            <Dialog.Title className="min-w-0 truncate text-[13.5px] font-medium">{refd.name}</Dialog.Title>
            <Dialog.Description className="sr-only">{t("Preview of the file")}</Dialog.Description>
            <span className="text-[12px] text-faint">{bytes(refd.size)}</span>
            <div className="ml-auto flex items-center gap-1">
              <a href={api().contentUrl(refd.attachment_id, true)} download={refd.name}>
                <Button>
                  <Download size={14} />
                  {t("Download")}
                </Button>
              </a>
              <SaveAs id={refd.attachment_id} />
              <Dialog.Close asChild>
                <IconButton label={t("Close")}>
                  <X size={16} />
                </IconButton>
              </Dialog.Close>
            </div>
          </div>
          <div className="min-h-0 flex-1 overflow-auto bg-panel">
            {m.startsWith("image/") ? (
              <img src={url} alt={refd.name} className="mx-auto max-h-full max-w-full object-contain p-4" />
            ) : m.startsWith("video/") ? (
              <video src={url} controls className="mx-auto max-h-full max-w-full p-4" />
            ) : m.startsWith("audio/") ? (
              <audio src={url} controls className="m-6" />
            ) : (
              <iframe title={refd.name} src={url} className="h-full w-full border-0 bg-white" {...(m === "application/pdf" ? {} : { sandbox: "" })} />
            )}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

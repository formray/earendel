import { useEffect, useRef, useState } from "react";
import { Globe, Save, WrapText } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, cx, IconButton, Spinner } from "@/kit";
import type { Artifact } from "@/pages/artifacts/api";
import { openDeliveredPage } from "@/state/answerLinks";
import { api, useStore } from "@/state/store";
import { project } from "../api";
import { showHtml } from "../browser/delivered";
import { CodeEditor } from "../editor/CodeEditor";
import { lockReason, openRefusal, saveRefusal } from "./refusals";
import { useFileSelection } from "./selection";
import type { DocState } from "./useDocument";

/** An inert template keeps untrusted scripts and resource loads out of the chat. */
function needsProject(text: string) {
  const template = document.createElement("template");
  template.innerHTML = text;
  const relative = (value: string) => !!value.trim() && !/^(?:[a-z][a-z0-9+.-]*:|\/|#)/i.test(value.trim());
  for (const el of template.content.querySelectorAll("[src],link[href],object[data],[poster]")) {
    if (["src", "href", "data", "poster"].some((attr) => relative(el.getAttribute(attr) ?? ""))) return true;
  }
  for (const el of template.content.querySelectorAll("style,[style],script:not([src])")) {
    const css = el.tagName === "STYLE" ? el.textContent : el.getAttribute("style");
    for (const match of (css ?? "").matchAll(/(?:\burl\(\s*["']?|@import\s+["'])([^"')\s]+)/gi)) {
      if (relative(match[1]!)) return true;
    }
    if (el.tagName !== "SCRIPT") continue;
    // Static imports and re-exports only resolve in modules. A bundled classic script
    // can contain prose such as 'from "srgb-linear"' with no files to serve.
    const source = el.textContent ?? "";
    if (el.getAttribute("type")?.trim().toLowerCase() === "module") {
      for (const match of source.matchAll(/\b(?:import\s*|from\s*)["']([^"']+)["']/g)) {
        if (relative(match[1]!)) return true;
      }
    }
    for (const match of source.matchAll(/\b(?:import|fetch)\s*\(\s*["']([^"']+)["']/g)) {
      if (relative(match[1]!)) return true;
    }
  }
  return false;
}

function openProjectPage(conversation: string, path: string, signal: AbortSignal) {
  const owner = useStore.getState().conv?.conversation.project;
  return openDeliveredPage({
    current: () => {
      const chat = useStore.getState().conv?.conversation;
      return !signal.aborted && chat?.id === conversation && chat.project === owner && useFileSelection.getState().path === path;
    },
    resolve: async () => {
      // The host may group several chats under a project. Match the Files root and the full path.
      const [{ dir }, { artifacts }] = await Promise.all([
        project.info(conversation),
        api().host().request<{ artifacts: Artifact[] }>("GET", "/artifacts"),
      ]);
      return dir ? artifacts.find((a) => a.kind === "web" && a.project_path === dir && a.relative === path)?.id : undefined;
    },
  });
}

/**
 * The left of Files: the selected file at once. Text in the editor (saved with ⌘S or Save),
 * images, PDF, audio and video in a viewer, and a sentence for anything else.
 */
export function FilePreview({ conversation, doc, arcWorking, edit, save, resolve }: {
  conversation: string;
  doc: DocState;
  arcWorking: boolean;
  edit: (text: string) => void;
  save: () => Promise<boolean>;
  resolve: (keepMine: boolean) => void;
}) {
  const t = useT();
  const [wrap, setWrap] = useState(false);
  const preview = useRef<AbortController | null>(null);
  const filePath = doc.status === "open" ? doc.path : null;
  const text = doc.status === "open" ? doc.text : null;
  useEffect(() => {
    const current = new AbortController();
    preview.current = current;
    return () => current.abort();
  }, [conversation, filePath, text]);
  if (doc.status === "none") return <Quiet text={t("Opened files appear here")} />;
  if (doc.status === "loading") return <div className="flex h-full items-center justify-center text-muted"><Spinner /></div>;
  if (doc.status === "failed") {
    return <Quiet text={openRefusal(t, doc.httpStatus, doc.code)} />;
  }
  const { file, path } = doc;
  const name = path.split("/").pop() ?? path;
  const url = project.contentUrl(conversation, path);
  if (file.kind === "binary") return <Quiet text={t("Binary file: no preview.")} />;
  if (file.kind === "too_large") return <Quiet text={t("The file is too large for the editor (over 10 MB).")} />;
  if (file.kind === "media") return <Media url={url} type={file.media_type} name={name} />;

  const locked = lockReason(t, doc, arcWorking);
  const html = /\.html?$/i.test(name);
  const status = doc.refused ? saveRefusal(t, doc.refused) : locked;
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2 text-small">
        <span className={cx("min-w-0 truncate font-medium", doc.dirty && "text-ink")} title={doc.dirty ? t("Unsaved changes") : path}>
          {doc.dirty && <span className="mr-1 text-accent">●</span>}
          {name}
        </span>
        {status && <span className={cx("min-w-0 truncate", doc.refused ? "text-bad" : "text-muted")} title={status}>· {status}</span>}
        <span className="ml-auto" />
        {html && (
          <Button variant="quiet" size="xs" onClick={() => {
            if (!doc.dirty && preview.current && needsProject(doc.text)) void openProjectPage(conversation, path, preview.current.signal);
            else showHtml(doc.text, name, url);
          }}>
            <Globe size={12} />
            {t("Open in browser")}
          </Button>
        )}
        <IconButton label={t("Line wrap") + " (⌥⌘Z)"} aria-pressed={wrap} className={cx(wrap && "text-accent")} onClick={() => setWrap(!wrap)}>
          <WrapText size={14} />
        </IconButton>
        <Button variant="quiet" size="xs" className={cx(doc.dirty && !locked && "text-accent")} disabled={!doc.dirty || !!locked || doc.saving} title={t("Save the file (⌘S)")} onClick={() => void save()}>
          <Save size={12} />
          {t("Save")}
        </Button>
      </div>
      <div className="min-h-0 flex-1">
        <CodeEditor docKey={path} name={name} text={doc.text} readOnly={!!locked} wrap={wrap} onEdit={edit} onSave={() => !locked && void save()} onToggleWrap={() => setWrap((w) => !w)} />
      </div>
      {doc.conflict && (
        <ConfirmDialog
          title={t("“{name}” changed on disk while you were editing it.", { name })}
          text={t("Keep your changes (a save overwrites the version on disk) or take the version on disk (your changes are lost).")}
          action={t("Keep my changes")}
          cancel={t("Use the disk version")}
          onConfirm={() => resolve(true)}
          onCancel={() => resolve(false)}
          onClose={() => undefined}
        />
      )}
    </div>
  );
}

function Media({ url, type, name }: { url: string; type: string; name: string }) {
  const box = "max-h-full max-w-full";
  return (
    <div className="flex h-full items-center justify-center overflow-auto bg-panel p-3">
      {type.startsWith("image/") ? (
        <img src={url} alt={name} className={cx(box, "object-contain")} />
      ) : type.startsWith("video/") ? (
        <video src={url} controls className={box} />
      ) : type.startsWith("audio/") ? (
        <audio src={url} controls />
      ) : (
        <iframe title={name} src={url} className="h-full w-full border-0" />
      )}
    </div>
  );
}

export function Quiet({ text }: { text: string }) {
  return <p className="flex h-full items-center justify-center p-6 text-center text-small text-faint">{text}</p>;
}

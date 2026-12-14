import { create } from "zustand";
import type { Attachment, AttachmentRef } from "@/contract";
import type { ConvState } from "@/state/conversation";
import { useStore } from "@/state/store";
import { attachments, project } from "../api";
import { openSection } from "../store";
import { revealFile, useFileSelection } from "./selection";

/** The editor's limit, as for project files (loader.js: 10 MB). */
const MAX_BYTES = 10 * 1024 * 1024;

/**
 * A chat file shown read-only in Files (3.11), over the project file `over` that was selected when it
 * opened; it goes when another file is chosen.
 */
export type AttachmentDoc = { id: string; conversation: string; name: string; html: boolean; over: string | null } & (
  | { status: "loading" }
  | { status: "ready"; text: string }
  | { status: "failed" }
);
export const useAttachmentDoc = create<{ doc: AttachmentDoc | null }>(() => ({ doc: null }));
export const closeAttachment = () => useAttachmentDoc.setState({ doc: null });

/** Text the editor shows (loader.js's text types, HTML included); media, PDF, archives and other bytes are not. */
export const isDocument = (media: string) =>
  media.startsWith("text/") || /^application\/([\w.+-]*\+)?(json|xml|javascript|ecmascript|x-sh|x-python|yaml|x-yaml|toml|sql|graphql)$/.test(media);

type Found = AttachmentRef & { project_path?: string | null };

/** The file `id` as the store, a message or a job's delivery of the shown chat names it. */
export function findAttachment(id: string, known: Record<string, Attachment>, conv: ConvState | null): Found | null {
  const a = known[id];
  if (a) return { attachment_id: a.id, name: a.name, media_type: a.media_type, size: a.size, project_path: a.project_path };
  for (const m of Object.values(conv?.messages ?? {})) for (const r of m.attachments ?? []) if (r.attachment_id === id) return r;
  for (const j of Object.values(conv?.jobs ?? {})) for (const r of j.delivery?.files ?? []) if (r.attachment_id === id) return r;
  return null;
}

/**
 * `open-attachment` (N7.3): a document opens read-only in Files beside the chat, an HTML page with «Open in
 * browser»; when the chat's project holds the same path with the same text, that project file opens
 * instead (EarendelWindow, LEARNINGS 2026-12-03). False for anything else: the chat shows its own preview.
 */
export function openAttachment(id: string): boolean {
  const { attachments: known, conv } = useStore.getState();
  const file = findAttachment(id, known, conv);
  const conversation = conv?.conversation.id;
  if (!file || !conversation || !isDocument(file.media_type) || file.size > MAX_BYTES) return false;
  const shown = { id, conversation, name: file.name, html: /\.html?$/i.test(file.name) || file.media_type.startsWith("text/html"), over: useFileSelection.getState().path };
  useAttachmentDoc.setState({ doc: { ...shown, status: "loading" } });
  openSection("files");
  const current = () => useAttachmentDoc.getState().doc?.id === id;
  void attachments.text(id).then(
    async (text) => {
      const path = file.project_path || file.name;
      const same = await project.read(conversation, path).then((p) => p.text === text, () => false);
      if (!current()) return;
      if (same) {
        closeAttachment();
        revealFile(path);
      } else useAttachmentDoc.setState({ doc: { ...shown, status: "ready", text } });
    },
    () => current() && useAttachmentDoc.setState({ doc: { ...shown, status: "failed" } }),
  );
  return true;
}

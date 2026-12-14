import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "@/api/client";
import { project } from "../api";
import { setUnsaved } from "../store";
import { followDisk } from "./followDisk";
import { useFileSelection } from "./selection";
import type { ProjectFile } from "@/contract";

/** How often the open file is compared with the disk (today's 10 s refresh). */
const CHECK_MS = 10_000;

export type DocState =
  | { status: "none" }
  | { status: "loading"; path: string }
  | { status: "failed"; path: string; code: string; httpStatus: number }
  | {
      status: "open";
      path: string;
      file: ProjectFile;
      /** What the editor shows; differs from `file.text` while edited. */
      text: string;
      dirty: boolean;
      /** The disk changed under an edit: the person picks which to keep. */
      conflict: ProjectFile | null;
      /** The file went away from disk while edited. */
      deleted: boolean;
      saving: boolean;
      /** The last save's refusal code, shown until the next edit or save. */
      refused: string | null;
    };

const failure = (path: string, e: unknown): DocState => ({ status: "failed", path, code: e instanceof ApiError ? e.code : "unreachable", httpStatus: e instanceof ApiError ? e.status : 0 });

/**
 * The file Files shows: read through the host, followed on disk, edited and saved with the stamp
 * that was read (a change on disk answers 409 and becomes a choice, never a silent overwrite).
 */
export function useDocument(conversation: string | null, path: string | null) {
  const [read, setDoc] = useState<DocState>({ status: "none" });
  const doc: DocState = !conversation || !path ? { status: "none" } : read.status === "none" || read.path !== path ? { status: "loading", path } : read;
  const current = useRef(doc);
  const dirty = doc.status === "open" && doc.dirty;
  useEffect(() => {
    current.current = doc;
  });
  useEffect(() => setUnsaved("files", dirty), [dirty]);
  useEffect(() => () => setUnsaved("files", false), []);

  useEffect(() => {
    if (!conversation || !path) return;
    let live = true;
    project.read(conversation, path).then(
      (file) => live && setDoc({ status: "open", path, file, text: file.text ?? "", dirty: false, conflict: null, deleted: false, saving: false, refused: null }),
      (e: unknown) => live && setDoc(failure(path, e)),
    );
    const check = setInterval(() => {
      const d = current.current;
      if (d.status !== "open" || d.saving) return;
      project.read(conversation, path).then(
        (file) => {
          if (live) setDoc((now) => (now.status !== "open" || now.path !== path ? now : followDisk(now, file)));
        },
        (e: unknown) => {
          if (!live || !(e instanceof ApiError && e.status === 404)) return;
          const d = current.current;
          if (d.status === "open" && d.path === path && !d.dirty) useFileSelection.setState({ path: null });
          else setDoc((now) => (now.status === "open" && now.path === path ? { ...now, deleted: true } : now));
        },
      );
    }, CHECK_MS);
    return () => {
      live = false;
      clearInterval(check);
    };
  }, [conversation, path]);

  const edit = useCallback((text: string) => setDoc((d) => (d.status === "open" ? { ...d, text, dirty: text !== (d.file.text ?? ""), refused: null } : d)), []);

  /** Saves; true when the disk now has the edit. */
  const save = useCallback(async (): Promise<boolean> => {
    const d = current.current;
    if (!conversation || d.status !== "open" || !d.dirty) return d.status === "open";
    setDoc({ ...d, saving: true });
    try {
      const { stamp, size } = await project.write(conversation, d.path, d.text, d.file.stamp);
      setDoc((now) => (now.status === "open" ? { ...now, file: { ...now.file, text: d.text, stamp, size }, dirty: now.text !== d.text, saving: false, deleted: false } : now));
      return true;
    } catch (e) {
      const code = e instanceof ApiError ? e.code : "unreachable";
      setDoc((now) => (now.status === "open" ? { ...now, saving: false, refused: code } : now));
      if (code === "changed_on_disk") void project.read(conversation, d.path).then((file) => setDoc((now) => (now.status === "open" ? { ...now, conflict: file } : now)), () => undefined);
      return false;
    }
  }, [conversation]);

  /** The conflict's answer: keep the edit (a save then overwrites the disk) or take the disk's text. */
  const resolve = useCallback((keepMine: boolean) => {
    setDoc((d) => {
      if (d.status !== "open" || !d.conflict) return d;
      return keepMine ? { ...d, file: d.conflict, conflict: null, refused: null } : { ...d, file: d.conflict, text: d.conflict.text ?? "", dirty: false, conflict: null, refused: null };
    });
  }, []);

  /** Drops the edit (Don't Save). */
  const discard = useCallback(() => setDoc((d) => (d.status === "open" ? { ...d, text: d.file.text ?? "", dirty: false } : d)), []);

  return { doc, edit, save, resolve, discard };
}

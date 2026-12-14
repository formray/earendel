import { useCallback, useEffect, useState } from "react";
import { ApiError } from "@/api/client";
import { project } from "../api";
import { useWorkspace } from "../store";
import { readProjectTree, type TreeState } from "./readTree";

/** Read again this often while Files shows (today's 10 s), keeping open folders and the selection. */
const REFRESH_MS = 10_000;

/** The shown chat's project folder: its top and each open folder, one host listing each. */
export function useProjectTree(conversation: string | null, openFolders: readonly string[]) {
  const [tree, setTree] = useState<TreeState>({ status: "loading" });
  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((n) => n + 1), []);
  const wanted = ["", ...openFolders].join("\n");

  useEffect(() => {
    const id = setInterval(refresh, REFRESH_MS);
    return () => clearInterval(id);
  }, [refresh]);

  // An undo or redo, here or in another window, put files back: the list follows at once.
  const restores = useWorkspace((s) => s.restores);
  useEffect(() => {
    if (!conversation) return;
    let live = true;
    const routes = { info: () => project.info(conversation), folder: (path: string) => project.folder(conversation, path) };
    readProjectTree(routes, wanted.split("\n")).then(
      (t) => live && setTree(t),
      (e: unknown) => live && setTree({ status: "failed", httpStatus: e instanceof ApiError ? e.status : 0, code: e instanceof ApiError ? e.code : "unreachable" }),
    );
    return () => {
      live = false;
    };
  }, [conversation, wanted, tick, restores]);

  return { tree: conversation ? tree : ({ status: "none" } as TreeState), refresh };
}

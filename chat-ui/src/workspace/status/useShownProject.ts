import { useEffect, useState } from "react";
import type { ProjectInfo } from "@/contract";
import { useRoute } from "@/state/route";
import { projectIdOfDir, useProjectName, useRenamed } from "@/state/projects";
import { useStore } from "@/state/store";
import { project } from "../api";
import { latestProjectJob } from "../jobs";
import { statusProject } from "../project";

/**
 * The shown chat's project and its newest job. The host's answer is read again when the chat or its
 * newest job's state changes (a job may make the folder); the last answer stays shown meanwhile.
 */
export function useShownProject() {
  const route = useRoute();
  const conv = useStore((s) => (s.conv && s.conv.conversation.id === route ? s.conv : null));
  const job = latestProjectJob(conv);
  const id = conv?.conversation.id ?? null;
  const [read, setRead] = useState<{ id: string; info: ProjectInfo | null } | null>(null);
  // A move (the chat's own project) asks the host again too: its answer then names the new folder.
  const jobKey = `${job ? `${job.id}:${job.status}` : ""}|${conv?.conversation.project ?? ""}`;

  useEffect(() => {
    if (!id) return;
    let live = true;
    project.info(id).then(
      (info) => live && setRead({ id, info }),
      () => live && setRead({ id, info: null }),
    );
    return () => {
      live = false;
    };
  }, [id, jobKey]);

  // The sidebar's name for the same project (renames, a job's readable name), else the host's.
  const sidebarId = conv?.conversation.project?.trim() || (job?.project_dir ? projectIdOfDir(job.project_dir) : null);
  const label = useProjectName();
  const renamed = useRenamed();
  const hostName = id ? statusProject(read?.id === id ? read.info : null, job?.project) : null;
  // The host's name wins unless it is only the folder's own name (a chat-made folder) or the person renamed it.
  const folder = sidebarId?.split("/").pop();
  const bare = !!hostName && !!folder && (hostName === sidebarId || hostName === folder || hostName === folder.replace(/-[0-9a-f]{6}$/, ""));
  // A project the chat names (the composer's chip, a move) is shown at once: the host's answer names the folder of
  // the last job until the next one runs there.
  const named = conv?.conversation.project?.trim();
  const name = named ? label(named) : hostName && sidebarId && (bare || renamed[sidebarId]) ? label(sidebarId) : hostName;
  return { name, job };
}

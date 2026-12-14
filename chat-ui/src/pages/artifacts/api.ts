import { ApiError, type ChatApi } from "@/api/client";
import { hostApi } from "../host";

/*
 * Artifacts as the host lists them (host/crates/host/src/task_loop/artifacts.rs), under the chat API as
 * proposed in gap G4 (docs/0.6.0/pages-progress.md). These shapes move to the generated contract when
 * session 2 mounts the routes; this file is the only one that names them.
 */

export type ArtifactKind = "program" | "file" | "image" | "document" | "web";

export type Artifact = {
  /** 32 hex characters. */
  id: string;
  name: string;
  relative: string;
  kind: ArtifactKind;
  preview?: "image" | "pdf" | "html" | "text" | null;
  size: number;
  /** Seconds. */
  modified: number;
  path: string;
  project: string;
  project_path: string;
  chat_id?: string | null;
  chat_title?: string | null;
  verification?: { verified?: boolean; label?: string; detail?: string } | null;
  desktop_saved?: boolean;
};

export type DesktopCopy = { saved: boolean; name?: string; path?: string; reason?: string };

const id = (value: string) => encodeURIComponent(value);

export function artifactsApi(api: ChatApi) {
  const host = hostApi(api);
  return {
    list: () => host.request<{ artifacts: Artifact[] }>("GET", "/artifacts").then((r) => r.artifacts),
    /** The file's bytes for a preview; the host answers 404 when it is gone, 415 when it has no preview. */
    async content(artifact: string): Promise<Blob> {
      const headers: Record<string, string> = host.endpoint.token ? { Authorization: `Bearer ${host.endpoint.token}` } : {};
      const res = await fetch(`${host.base}/artifacts/${id(artifact)}/content`, { headers, credentials: "include" });
      if (!res.ok) throw new ApiError(res.status, ((await res.json().catch(() => ({}))) as { reason?: string }).reason ?? `http_${res.status}`, "");
      return res.blob();
    },
    /** A web page served live by the host, with its console, for the shell's browser view. */
    live: (artifact: string) => host.request<{ url: string }>("POST", `/artifacts/${id(artifact)}/live`),
    /** Stops the live preview's server (the host keeps one at a time). */
    stopLive: () => host.request<unknown>("POST", "/artifacts/live/stop"),
    desktop: (artifact: string) => host.request<DesktopCopy>("POST", `/artifacts/${id(artifact)}/desktop`),
  };
}

export type ArtifactsApi = ReturnType<typeof artifactsApi>;

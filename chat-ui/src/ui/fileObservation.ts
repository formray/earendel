import { api } from "@/state/store";

// Only the local authenticated host sees the two opaque ids. No file names,
// bytes or URLs are written to the observations table or sent to a provider.
type Target = { id: string; attachment_id: string };
type Observation = { kind: "download"; outcome: "requested" | "ok" | "error" } | { kind: "reopen"; outcome: "requested" | "loaded" | "error" };

export function observeFile(target: Target | undefined, event: Observation) {
  if (!target) return;
  const host = api().host?.();
  if (host) void host.request("POST", "/diagnostics/file", { ...target, ...event }).catch(() => undefined);
}

// WebKit reports completion independently of the card (possibly after a
// navigation). Never attribute another link's result to the current chat.
const pending = new Map<string, Target[]>();
export function requestDownload(target: Target | undefined) {
  if (!target) return;
  observeFile(target, { kind: "download", outcome: "requested" });
  const url = new URL(api().contentUrl(target.attachment_id, true), window.location.href).href;
  const queue = pending.get(url) ?? [];
  queue.push(target);
  pending.set(url, queue);
  if (pending.size > 64) pending.delete(pending.keys().next().value!);
}

export function finishDownload(url: string | undefined, success: boolean) {
  if (!url) return;
  const queue = pending.get(url);
  if (!queue) return;
  const target = queue.shift();
  if (!queue.length) pending.delete(url);
  observeFile(target, { kind: "download", outcome: success ? "ok" : "error" });
}

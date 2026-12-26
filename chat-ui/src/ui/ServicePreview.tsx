import { useEffect, useRef, useState } from "react";
import { Play, Square } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, Spinner } from "@/kit";
import { api } from "@/state/store";
import { useProposalOpener } from "@/state/idleComposer";
import { watchSelection } from "@/state/route";
import { runCommand } from "@/frame/shell";
import { showLive } from "@/pages/artifacts/live";
import { stillHere } from "@/workspace/terminal/session";
import type { Delegation } from "@/state/delegation";

export function isServiceFile(path: string, text: string) {
  return ["server.py", "app.py", "main.js", "server.js"].includes(path) &&
    /HTTPServer|http\.server|\.listen\s*\(|\.serve_forever\s*\(|\.run\s*\(|createServer\s*\(|uvicorn\.run/.test(text);
}


export function ServicePreview({ flow, project }: { flow: Delegation; project: string }) {
  const feed = useProposalOpener(s => s.feed);
  const { latest: row, check } = flow;
  const chat = row.conversation_id;
  if (!feed || feed.conversation !== chat || feed.project !== project || row.proposal?.state !== "applied" ||
      check?.status !== "passed" || ![chat, row.id].every(x => /^[0-9a-f]{32}$/.test(x))) return null;
  // A later edit may update a helper rather than the entry point. The host checks
  // the newest receipt and all earlier files again before making a temporary copy.
  const applied = feed.rows.filter(a => a.conversation_id === chat && a.proposal?.state === "applied")
    .sort((a,b) => (feed.checks[b.id]?.checked_at ?? 0) - (feed.checks[a.id]?.checked_at ?? 0));
  if (applied[0]?.id !== row.id) return null;
  const files = applied.flatMap(a => a.proposal?.files ?? []);
  const entry = files.find((f,i) => files.findIndex(other => other.path === f.path) === i && isServiceFile(f.path,f.after));
  return entry ? <ServiceControls key={row.id} chat={chat} id={row.id} project={project} entry={entry.path} /> : null;
}

function localAddress(value: unknown) {
  if (typeof value !== "string" || !URL.canParse(value)) return null;
  const url = new URL(value);
  return url.protocol === "http:" && url.hostname === "127.0.0.1" && url.port && url.port !== location.port &&
    !url.username && !url.password && !url.search && !url.hash ? url.href : null;
}

function ServiceControls({chat,id,project,entry}:{chat:string;id:string;project:string;entry:string}) {
  const t = useT();
  const [url,setUrl] = useState<string | null>(null);
  const [pending,setPending] = useState(false);
  const [stopped,setStopped] = useState(false);
  const [failed,setFailed] = useState(false);
  const op = useRef(0);
  const base = "/artifacts/" + id + "/service/" + chat;
  const here = () => stillHere(chat,project);
  useEffect(() => {
    if (pending) return;
    let active = true;
    const seq = op.current;
    const read = async () => {
      try {
        const res = await api().host().request<{url?:string}>("GET", base + "/status");
        if (active && op.current === seq) {
          const address = localAddress(res.url);
          if (url && !address) setStopped(true);
          if (address) setFailed(false);
          setUrl(address);
        }
      } catch {
        if (active && op.current === seq && url) setFailed(true);
      }
    };
    void read();
    const timer = url ? setInterval(read,5000) : undefined;
    return () => {active=false; clearInterval(timer);};
  },[base,pending,url]);

  async function stop() {
    await api().host().request("POST",base + "/stop");
    setUrl(null);
    setStopped(true);
  }
  function show(link:string) {
    showLive(link,stop);
    runCommand("open-url",link);
  }
  async function toggle() {
    if (pending || !here()) return;
    const current = watchSelection();
    ++op.current;
    setPending(true);
    setStopped(false);
    setFailed(false);
    try {
      if (url) await stop();
      else {
        const res = await api().host().request<{url:string}>("POST",base + "/start/" + entry);
        const link = localAddress(res.url);
        if (!link) throw new Error("Invalid local service address");
        if (!current() || !here()) { await stop(); return; }
        setUrl(link);
        show(link);
      }
    } catch { setFailed(true); }
    finally { setPending(false); }
  }
  return <div className="space-y-2 border-t border-line pt-2.5">
    {stopped && !url && <p role="status">{t("Service stopped")}</p>}
    {url ? <p role="status" className="text-ok">{t("Service responded on this Mac")}</p> :
      <p className="text-muted">{t("Run {file} on this Mac in a temporary copy. Closing the preview clears its data.", {file:entry})}</p>}
    <div className="flex flex-wrap gap-2">
      {url && <Button variant="primary" size="sm" disabled={pending} onClick={() => {if(here()) show(url);}}>{t("Open service")}</Button>}
      <Button variant={url ? "plain" : "primary"} size="sm" disabled={pending} onClick={() => void toggle()}>
        {pending ? <Spinner/> : url ? <Square size={13} aria-hidden /> : <Play size={14} aria-hidden />}
        {pending ? url ? t("Stopping service…") : t("Starting service…") : url ? t("Stop service") : t("Start service")}
      </Button>
    </div>
    {failed && <p role="alert" className="text-warn">{url ? t("Could not confirm the service status.") :
      t("The service did not start. Check the files, dependencies and Open terminal setting.")}</p>}
  </div>;
}

import { useEffect, useState } from "react";
import { Monitor, PanelsTopLeft, RotateCw, TerminalSquare } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, Dialog, IconButton, Input, List, ListRow, Notice, Segmented, Spinner } from "@/kit";
import { useProjectName } from "@/state/projects";
import { terminals, type NewSession, type ProjectSessions, type SessionKind, type TerminalSession } from "../api";
import { sessionRefusal } from "./refusals";
import { SESSION_PROGRAM, stillHere, validAlias, validFolder, validName } from "./session";
import { openShell } from "./shells";

type Scope = { conversation: string; project: string };
type Choice = NewSession | TerminalSession;

/** Keyed by the chat and its project. Opening the list never attaches to a session. */
export function Sessions({ conversation, project }: Scope) {
  const t = useT();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="xs" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <PanelsTopLeft size={13} aria-hidden />{t("Sessions")}
      </Button>
      {open && (conversation && project
        ? <SessionList conversation={conversation} project={project} close={() => setOpen(false)} />
        : <Dialog title={t("Project sessions")} description={t("Open a chat in an existing project to use sessions.")}
            onClose={() => setOpen(false)} footer={<Button onClick={() => setOpen(false)}>{t("Close")}</Button>} />)}
    </>
  );
}

function SessionList({ conversation, project, close }: Scope & { close: () => void }) {
  const t = useT();
  const label = useProjectName();
  const [data, setData] = useState<ProjectSessions | null>(null);
  const [revision, setRevision] = useState(0);
  const [failure, setFailure] = useState<string | null>(null);
  const [creating, setCreating] = useState<NewSession | null>(null);
  const [ending, setEnding] = useState<TerminalSession | null>(null);
  const [opening, setOpening] = useState(false);
  const heading = label(project);

  useEffect(() => {
    let active = true;
    terminals.sessions(conversation).then(
      value => { if (active) setData(value); },
      error => { if (active) setFailure(sessionRefusal(error)); },
    );
    return () => { active = false; };
  }, [conversation, revision]);

  function refresh() {
    setData(null);
    setFailure(null);
    setRevision(n => n + 1);
  }
  async function launch(session: Choice) {
    if (opening || !stillHere(conversation, project)) return;
    setOpening(true);
    setFailure(null);
    try {
      await openShell(conversation, { project, session });
      close();
    } catch (error) {
      setFailure(sessionRefusal(error));
      setOpening(false);
    }
  }

  if (ending) return (
    <ConfirmDialog title={t("End {name}?", { name: ending.name })} action={t("End|session")} danger
      text={ending.kind === "ssh"
        ? t("This ends only the local session for {host}. Remote processes keep running. Use exit in the remote shell to close it.", { host: ending.host || "SSH" })
        : t("This closes the tmux session in {project} and stops its programs for everyone attached. Unsaved work may be lost.", { project: heading })}
      onClose={() => setEnding(null)}
      onConfirm={async () => {
        if (!stillHere(conversation, project)) return;
        try {
          await terminals.endSession(conversation, ending.id);
          refresh();
        } catch (error) {
          setFailure(sessionRefusal(error));
        }
      }} />
  );

  const loading = !data && !failure;
  const back = () => {
    if (opening) return;
    if (creating) { setCreating(null); setFailure(null); }
    else close();
  };
  return (
    <Dialog tall width={552} title={creating ? t("New session") : t("Project sessions")} onClose={back}
      description={<span className="block truncate" title={project}>{t("Project {name}", { name: heading })}</span>}
      footer={!creating && <>
        <IconButton label={t("Refresh")} disabled={loading || opening} onClick={refresh} className="mr-auto">
          <RotateCw aria-hidden size={15} />
        </IconButton>
        <Button variant="quiet" disabled={opening} onClick={close}>{t("Close")}</Button>
        {data?.tmux && <Button variant="primary" disabled={opening} onClick={() => { setCreating({ kind: "shell", name: "" }); setFailure(null); }}>{t("New session")}</Button>}
      </>}>
      {failure && <Notice>{t(failure)}</Notice>}
      {loading && <p role="status" className="flex items-center gap-2 text-ui text-muted"><Spinner />{t("Loading…")}</p>}
      {data && (!data.tmux
        ? <Notice tone="warn">{t("tmux is not available on this Mac. Install it to use persistent sessions.")}</Notice>
        : creating
          ? <NewSessionForm initial={creating} agents={data.agents} cancel={back} busy={opening} launch={launch} />
          : <>
              <p className="mb-3 text-[13px] leading-relaxed text-muted">
                {t("Closing a tab disconnects you. The tmux session keeps running until you end it.")}
              </p>
              {data.sessions.length > 0
                ? <List label={t("Project sessions")}>
                    {data.sessions.map(session => (
                      <SessionRow key={session.id} session={session} busy={opening} launch={launch} end={setEnding}
                        retry={draft => { setFailure(null); setCreating(draft); }} />
                    ))}
                  </List>
                : <p className="rounded-card border border-dashed border-line p-5 text-center text-ui text-muted">{t("No sessions in this project yet.")}</p>}
            </>)}
    </Dialog>
  );
}

function SessionRow({ session, busy, launch, end, retry }: {
  retry: (draft: NewSession) => void;
  session: TerminalSession; busy: boolean; launch: (session: Choice) => void; end: (session: TerminalSession) => void;
}) {
  const t = useT();
  const { kind, name, host, folder, exit_code, exited, attached } = session;
  const state = attached ? t("Attached") : t("Detached");
  const result = exited && [exit_code === 0 ? t("Process ended") : t("Failed|session"), exit_code != null && t("Exit code {code}", { code: exit_code })].filter(Boolean).join(" · ");
  const remote = kind === "ssh" && [host, folder].filter(Boolean).join(" / ");
  return (
    <ListRow title={<span title={name}>{name}</span>} leading={kind === "ssh" ? <Monitor size={17} aria-hidden /> : <TerminalSquare size={17} aria-hidden />}
      detail={<>
        {SESSION_PROGRAM[kind]} · <span>{state}</span>
        {remote && <span className="block truncate" title={remote}>{remote}</span>}
        {result && <span className={exit_code !== 0 ? "block text-bad" : "block"}>{result}</span>}
      </>}>
      {exited && kind === "ssh" && host && folder &&
        <Button size="sm" disabled={busy} onClick={() => retry({ name, kind, host, folder })}>{t("Try again")}</Button>}
      <Button size="sm" disabled={busy} onClick={() => launch(session)}
        aria-label={exited ? t("View output for {name}", { name }) : t("Reconnect {name}", { name })}>
        {exited ? t("View output") : t("Reconnect")}
      </Button>
      <Button size="sm" disabled={busy} variant="quiet" onClick={() => end(session)} aria-label={t("End {name}", { name })}>{t("End|session")}</Button>
    </ListRow>
  );
}

function NewSessionForm({ initial, agents, cancel, busy, launch }: {
  initial: NewSession;
  agents: string[]; cancel: () => void; busy: boolean; launch: (session: NewSession) => void;
}) {
  const t = useT();
  const [kind, setKind] = useState<SessionKind>(initial.kind);
  const [name, setName] = useState(initial.name);
  const [host, setHost] = useState(initial.host ?? "");
  const [folder, setFolder] = useState(initial.folder ?? "");
  const kinds = (Object.keys(SESSION_PROGRAM) as SessionKind[]).filter(k => k === "shell" || k === "ssh" || agents.includes(k));
  const ssh = kind === "ssh";
  const alias = host.trim(), path = folder.trim();
  const valid = validName(name.trim()) && (!ssh || (validAlias(alias) && validFolder(path)));
  return (
    <form className="space-y-4 text-[13px]" autoComplete="off" onSubmit={event => {
      event.preventDefault();
      if (valid && !busy) launch({ name: name.trim(), kind, ...(ssh && { host: alias, folder: path }) });
    }}>
      <label className="block space-y-1.5">
        <span>{t("Session name")}</span>
        <Input autoFocus required value={name} onChange={event => setName(event.target.value)} disabled={busy} />
      </label>
      {name && !validName(name.trim()) && <p className="text-warn">{t("Choose a name of 1 to 64 visible characters.")}</p>}
      <div className="space-y-1.5 overflow-x-auto [&_[role=radiogroup]]:max-w-full [&_[role=radiogroup]]:flex-wrap">
        <p>{t("Kind")}</p>
        <Segmented label={t("Kind")} disabled={busy} value={kind} onChange={setKind} options={kinds.map(id => ({ id, label: SESSION_PROGRAM[id] }))} />
      </div>
      <p className="text-[12.5px] leading-relaxed text-muted">
        {t("The Open level allows commands to change files and use the network with your Mac permissions.")}
      </p>
      {ssh ? <>
        <div className="grid grid-cols-2 gap-3">
          <label className="space-y-1.5">
            <span>{t("OpenSSH alias")}</span>
            <Input required placeholder="studio" value={host} disabled={busy} onChange={event => setHost(event.target.value)} />
          </label>
          <label className="space-y-1.5">
            <span>{t("Remote folder")}</span>
            <Input required placeholder="projects/demo" value={folder} disabled={busy} onChange={event => setFolder(event.target.value)} />
          </label>
        </div>
        {(alias && !validAlias(alias) || path && !validFolder(path)) && (
          <p className="text-warn">{t("Use a relative path. Start each part and the alias with a letter or digit. Only A–Z, a–z, 0–9, dots, hyphens and underscores are allowed. Each part can have up to 128 characters and the full path up to 512.")}</p>
        )}
        <p className="text-[12.5px] leading-relaxed text-muted">
          {t("Use a known OpenSSH host with no login prompts. The Unix server needs python3 and tmux in PATH. Enter a folder relative to your remote home. The same alias and folder reopen the same remote shell. Type exit there to close it.")}
        </p>
      </> : kind !== "shell" ? (
        <Notice tone="warn">{t("{agent} uses its own login in a separate profile. It may send project data over the network and incur charges. It cannot use the ChatGPT plan connected to Earendel.", { agent: SESSION_PROGRAM[kind] })}</Notice>
      ) : <p className="text-[12.5px] text-muted">{t("Only installed command-line agents are listed. No agent starts automatically.")}</p>}
      <div className="flex justify-end gap-2 pt-1">
        <Button variant="quiet" disabled={busy} onClick={cancel}>{t("Cancel")}</Button>
        <Button variant="primary" type="submit" disabled={!valid || busy}>{t("Start session")}</Button>
      </div>
    </form>
  );
}

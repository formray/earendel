import type { EarendelShell, MenuCommand } from "@shell";

/**
 * The one way the page talks to the Tauri shell (shell/bridge.d.ts, session 7's file):
 * `shell()` is the shell's own object (undefined in a plain browser: every caller must work without it);
 * `onCommand` registers what a menu command does; `onBeforeQuit` and `onSetup` are the other receivers.
 * Each area registers its own: nobody assigns `window.earendel` directly.
 */
export const shell = (): EarendelShell | undefined => window.earendelShell;

/**
 * Commands the page's own keys and buttons send too, besides the shell's menus. `open-url` (arg: the
 * address) shows a page in the Browser panel; `undo-job` (arg: a job id; none: the shown chat's newest job)
 * opens that job's review. `open-attachment` (arg: an attachment id) shows a chat file in the panel (a document
 * read-only in Files, a page in the Browser, N7.3); a handler returns false for a file it does not show, and the
 * chat then previews it itself.
 */
export type Command = MenuCommand | "search" | "new-tab" | "open-page" | "open-url" | "undo-job" | "open-attachment";
/** Returning `false` passes the command to the handler registered before (e.g. `find` outside the editor). */
type Handler = (arg?: string) => void | boolean;

const commands = new Map<Command, Handler[]>();
/**
 * A page's answer before the app quits (N6.11): "quit" when it asked its own question and the person
 * went on, "cancel" to stay, "ask" when it has nothing of its own (the shell then asks about running work).
 */
export type QuitAnswer = "quit" | "cancel" | "ask";
type QuitGuard = (o: { running: boolean }) => Promise<QuitAnswer>;
const quitGuards = new Set<QuitGuard>();
let setupReceiver: ((line: string) => void) | undefined;
const earlySetupLines: string[] = [];

/**
 * What `id` does. The newest handler is asked first; it returns `false` to pass the command on to the
 * one registered before it. Returns the unregister function (for effects).
 */
export function onCommand(id: Command, run: Handler): () => void {
  commands.set(id, [run, ...(commands.get(id) ?? [])]);
  return () => commands.set(id, (commands.get(id) ?? []).filter((h) => h !== run));
}

/** Runs a command as the shell would (keys, buttons and the reference page use it); false when no handler took it. */
export function runCommand(id: Command, arg?: string): boolean {
  for (const run of commands.get(id) ?? []) if (run(arg) !== false) return true;
  return false;
}

/** Asked before the app quits (6c's unsaved files). `running`: Arc is still working, for the page's own question. */
export function onBeforeQuit(guard: QuitGuard): () => void {
  quitGuards.add(guard);
  return () => quitGuards.delete(guard);
}

/** Guards one at a time (never two questions at once): the first "cancel" stays; any "quit" goes on; else "ask". */
async function beforeQuit(o: { running: boolean }): Promise<QuitAnswer> {
  let answer: QuitAnswer = "ask";
  for (const guard of [...quitGuards]) {
    const a = await guard(o);
    if (a === "cancel") return "cancel";
    if (a === "quit") answer = "quit";
  }
  return answer;
}

/**
 * The first-start setup page's receiver for the setup runner's lines (6d). Lines that arrive before it
 * listens (the page registers in an effect, after the shell may have sent some) are kept and handed over
 * in order when it does.
 */
export function onSetup(receive: (line: string) => void): () => void {
  setupReceiver = receive;
  for (const line of earlySetupLines.splice(0)) receive(line);
  return () => {
    if (setupReceiver === receive) setupReceiver = undefined;
  };
}

/** Installs `window.earendel` once, at start, and marks the page when the shell hosts it. */
export function installShellReceiver() {
  window.earendel = {
    command: (id, arg) => runCommand(id, arg),
    setup: (line) => (setupReceiver ? setupReceiver(line) : earlySetupLines.push(line)),
    beforeQuit: (o) => beforeQuit(o ?? { running: false }),
  };
  window.addEventListener("earendel:menu", (e) => runCommand(e.detail.id, e.detail.arg));
  const host = shell();
  if (!host) return;
  document.documentElement.dataset.shell = "tauri";
  // The page zoom scales CSS px; the title bar and its traffic lights stay native (52 and 92 points). The interface
  // scale is undone in index.css, which divides these two by --ui-scale.
  void host.zoom?.().then(fitTitleBar, () => {});
  window.addEventListener("earendel:zoom", (e) => fitTitleBar(e.detail.percent));
}

function fitTitleBar(percent: number) {
  const z = percent / 100;
  if (!(z > 0)) return;
  const root = document.documentElement.style;
  root.setProperty("--shell-topbar", `${52 / z}px`);
  root.setProperty("--shell-traffic-inset", `${92 / z}px`);
}

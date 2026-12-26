import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { ApiError } from "@/api/client";
import { afterSlide } from "@/kit";
import { translate } from "@/i18n/i18n";
import { chatProject } from "@/state/projects";
import { useStore } from "@/state/store";
import { terminals, token } from "../api";
import { loadTerminalFont, TERMINAL_FONT } from "./font";
import { inputSender } from "./input";
import { sessionRefusal, shellRefusal } from "./refusals";
import { SESSION_PROGRAM, stillHere, type SessionIntent } from "./session";
import { useShells, type ShellTab } from "./tabs";
import { TerminalStream } from "./stream";

/** The logo's Night and Paper in both appearances, with the 16 ANSI colours of today's terminal. */
const THEME: ITheme = {
  background: "#081321",
  foreground: "#f2f5f7",
  cursor: "#c7e6f3",
  cursorAccent: "#081321",
  selectionBackground: "rgba(199, 230, 243, 0.3)",
  black: "#1d1f24", red: "#d0544f", green: "#5fae6f", yellow: "#d7a541", blue: "#5b8fd6", magenta: "#b06fc8", cyan: "#4fb3bf", white: "#c8ccd2",
  brightBlack: "#6b7079", brightRed: "#f0716b", brightGreen: "#7fcb8d", brightYellow: "#f2c262", brightBlue: "#7ca9ee", brightMagenta: "#cb8ce0", brightCyan: "#6fd0db", brightWhite: "#f2f4f7",
};

/** A tab's screen and, once the host made it, its terminal (`host`), stream and input. */
type Live = { term: Terminal; fit: FitAddon; element: HTMLDivElement; conversation: string | null; intent?: SessionIntent; opened: boolean; host?: string; stream?: TerminalStream; send?: (data: string) => void };
const live = new Map<string, Live>();
function terminalFontSize() {
  const scale = Number(getComputedStyle(document.documentElement).getPropertyValue("--ui-scale"));
  return 12.5 * (scale > 0 && Number.isFinite(scale) ? scale : 1);
}
let counter = 0;

const t = (text: string, vars?: Record<string, string | number>) => translate(useStore.getState().settings?.language === "it" ? "it" : "en", text, vars);
const set = useShells.setState;
const patch = (id: string, p: Partial<ShellTab>) => set((s) => ({ shells: s.shells.map((x) => (x.id === id ? { ...x, ...p } : x)) }));

function ended(id: string) {
  if (useShells.getState().shells.find((x) => x.id === id)?.ended) return;
  const l = live.get(id);
  l?.term.write("\r\n" + (l.intent ? t("[Disconnected. Open Sessions to check or reconnect.]") : t("[Shell ended. Close the tab or open another with +.]")) + "\r\n");
  patch(id, { ended: true });
}

/**
 * A new shell tab for `conversation`, shown at once: the host opens it in the chat's project folder
 * (home without one) at the person's level. The host's terminal is made when the tab is first shown,
 * at the screen's real size, so the shell's first prompt is never redrawn for a narrower panel.
 */
export async function openShell(conversation: string | null, intent?: SessionIntent) {
  const chat = useStore.getState().conv?.conversation;
  const origin = chat && chat.id === conversation ? { chat: chat.id, project: chatProject(chat) } : undefined;
  await loadTerminalFont();
  if (intent && (!conversation || !stillHere(conversation, intent.project))) return;
  const term = new Terminal({
    fontFamily: TERMINAL_FONT, fontSize: terminalFontSize(), lineHeight: 1.15, theme: THEME,
    scrollback: 10_000, cursorBlink: true, allowProposedApi: true,
    // tmux and interactive agents can take the mouse. Keep Option-drag
    // available to xterm, without sending cursor movement to the program.
    macOptionClickForcesSelection: true, altClickMovesCursor: false,
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = "11";
  const element = document.createElement("div");
  element.className = "earendel-terminal-grid h-full w-full";
  counter += 1;
  const id = `shell-${counter}`;
  live.set(id, { term, fit, element, conversation, intent, opened: false });
  const session = intent?.session;
  const title = session ? `${session.name} · ${SESSION_PROGRAM[session.kind]}` : `${t("Terminal")} ${counter}`;
  set((s) => ({ shells: [...s.shells, { id, title, session, origin, cwd: "", fenced: false, ended: false }], shown: id }));
}

/** Makes the host's terminal for tab `id` at its screen's size and connects it. */
async function start(id: string, l: Live) {
  const number = id.slice("shell-".length);
  try {
    const { conversation, intent, term } = l;
    if (intent && (!conversation || !stillHere(conversation, intent.project))) return closeShell(id);
    const info = intent
      ? await terminals.attach(conversation!, intent.session, term.cols, term.rows)
      : await terminals.create({ conversation_id: conversation, cols: term.cols, rows: term.rows });
    if (live.get(id) !== l) return void terminals.close(info.id).catch(() => undefined);
    l.host = info.id;
    l.send = inputSender((data) => terminals.input(info.id, data));
    l.stream = new TerminalStream({
      url: terminals.streamUrl(info.id),
      token: token(),
      onOutput: (bytes) => l.term.write(bytes),
      onExit: () => ended(id),
      onGone: () => ended(id),
    });
    l.term.onData(l.send);
    l.term.onSelectionChange(() => {
      const selected = l.term.hasSelection();
      if (useShells.getState().shells.find(s => s.id === id)?.selected !== selected) patch(id, { selected });
    });
    l.term.onResize(({ cols, rows }) => void terminals.resize(info.id, cols, rows).catch(() => undefined));
    patch(id, { ...(!intent && { title: `${info.shell.split("/").pop() || "shell"} ${number}` }), cwd: info.cwd, fenced: info.level === "protected" });
    l.stream.start();
  } catch (e) {
    if (live.get(id) !== l) return;
    l.term.write((l.intent ? t(sessionRefusal(e)) : shellRefusal(t, e)) + "\r\n");
    patch(id, { ended: true });
  }
}

/** Only the explicit Add action reads selected text. Never inspect scrollback or the clipboard. */
export function readSelection(id: string) {
  const term = live.get(id)?.term;
  return useShells.getState().shown === id && term?.hasSelection() ? term.getSelection() : "";
}

/** Closes just this PTY (for tmux this detaches its client). Ending a session is a separate, confirmed action. */
export function closeShell(id: string) {
  const l = live.get(id);
  live.delete(id);
  l?.stream?.stop();
  l?.term.dispose();
  if (l?.host) void terminals.close(l.host).catch(() => undefined);
  set((s) => {
    const i = s.shells.findIndex((x) => x.id === id);
    const shells = s.shells.filter((x) => x.id !== id);
    const shown = s.shown !== id ? s.shown : (shells[Math.max(0, i - 1)]?.id ?? null);
    return { shells, shown };
  });
}

/** Stop on a shell's tab: the host interrupts its foreground program (Ctrl-C); a shell already ended says so. */
export function interrupt(id: string) {
  const host = live.get(id)?.host;
  if (host) void terminals.interrupt(host).catch((e: unknown) => e instanceof ApiError && e.status === 409 && ended(id));
}
/** Clear: form feed, as today's Clear (the shell redraws its prompt). */
export const clearShell = (id: string) => live.get(id)?.send?.("\x0c");

/**
 * Shows shell `id` inside `container` (the Terminal tab or the bottom strip): its screen moves
 * there with its scrollback, follows the container's size and takes the keyboard. Returns the
 * function that lets it go.
 */
export function attachShell(id: string, container: HTMLElement) {
  const l = live.get(id);
  if (!l) return () => {};
  container.appendChild(l.element);
  const resize = () => {
    if (container.clientWidth <= 0 || container.clientHeight <= 0) return;
    const size = terminalFontSize();
    if (l.term.options.fontSize !== size) l.term.options.fontSize = size;
    l.fit.fit();
  };
  if (!l.opened) {
    l.term.open(l.element);
    l.opened = true;
    resize();
    void start(id, l);
  } else resize();
  l.term.focus();
  // Fitted once a slide of the sidebar or a panel ends, not on each of its frames.
  let wait = () => {};
  const observer = new ResizeObserver(() => (wait(), (wait = afterSlide(resize))));
  observer.observe(container);
  observer.observe(l.element);
  return () => {
    wait();
    observer.disconnect();
    if (l.element.parentElement === container) container.removeChild(l.element);
  };
}

/** Hangs every shell up when the page goes away (closing the window, reloading or quitting). */
function closeAllShells() {
  for (const id of [...live.keys()]) closeShell(id);
}
window.addEventListener("pagehide", closeAllShells);

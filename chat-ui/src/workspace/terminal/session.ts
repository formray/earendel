import { currentRoute } from "@/state/route";
import { useStore } from "@/state/store";
import type { NewSession, SessionKind, TerminalSession } from "../api";

export const SESSION_PROGRAM: Record<SessionKind, string> = { shell: "Shell", codex: "Codex", claude: "Claude", grok: "Grok", hermes: "Hermes", ssh: "SSH" };
export type SessionIntent = { project: string; session: NewSession | TerminalSession };

/** Navigation or moving a chat invalidates a choice even while fonts are loading. */
export function stillHere(conversation: string, project: string) {
  const chat = useStore.getState().conv?.conversation;
  return currentRoute() === conversation && chat?.id === conversation && chat.project === project;
}

const segment = /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/;
export const validAlias = (alias: string) => segment.test(alias);
export const validFolder = (path: string) => path.length <= 512 && path.split("/").every(validAlias);
export const validName = (name: string) => !!name && [...name].length <= 64 && !/\p{Cc}/u.test(name);

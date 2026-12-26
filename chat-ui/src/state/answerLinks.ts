import { onCommand, runCommand, shell } from "@/frame/shell";
import { appLang, translate } from "@/i18n/i18n";
import { replacedLive } from "@/pages/artifacts/live";
import { currentRoute, watchSelection } from "./route";
import { api, toast, useStore } from "./store";

/**
 * The links the host writes into Arc's answers, which the chat answers itself instead of loading
 * (N7.5, today's ChatPolicy.swift): a page job's «Open» (`/earendel/open-page?id=<32 hex>&name=`,
 * answer.rs `open_page`) and the changes card's «Review or undo» (`/earendel/open-undo`, live.rs).
 * Only the page's own origin counts: the same path on another site is an ordinary link.
 */
export type AnswerLink = { kind: "page"; id: string } | { kind: "undo" };

export function answerLink(href: string | undefined): AnswerLink | null {
  if (!href) return null;
  let url: URL;
  try {
    url = new URL(href, location.href);
  } catch {
    return null;
  }
  if (url.origin !== location.origin) return null;
  if (url.pathname === "/earendel/open-undo") return { kind: "undo" };
  if (url.pathname !== "/earendel/open-page") return null;
  // The id goes into a host path: only 32 lowercase hex digits are one.
  const id = url.searchParams.get("id") ?? "";
  return /^[0-9a-f]{32}$/.test(id) ? { kind: "page", id } : null;
}

/** Does what the link asks: the review of the shown chat's job, or the delivered page in the Browser panel. */
export function followAnswerLink(link: AnswerLink) {
  if (link.kind === "undo") return runCommand("undo-job");
  void openDeliveredPage(link.id);
}

/**
 * A job's `delivery.open_url` (contract 1.15.3): the host's route `/earendel/artifacts/{id}/live`, which the
 * page posts as the person's «Open»; the artifact id, or null for anything else.
 */
export function deliveredPageId(openUrl: string | null | undefined): string | null {
  return /^\/earendel\/artifacts\/([0-9a-f]{32})\/live$/.exec(openUrl ?? "")?.[1] ?? null;
}

let latestOpen = 0;

/** Files must resolve the selected project's page before it can request a live preview. */
type PageLookup = { delegated?: true; resolve: () => Promise<string | undefined>; current: () => boolean };

/**
 * The host serves the page from a snapshot on a private loopback port (`POST /earendel/artifacts/{id}/live`,
 * as EarendelWindow `openInChatBrowser`); only an http address on 127.0.0.1 with its own port is opened.
 */
export async function openDeliveredPage(source: string | PageLookup, path?: string) {
  // The address can change before the store switches chats. Ignore the old chat's last render.
  const chat = currentRoute();
  const inChat = () => {
    const { activeId, conv } = useStore.getState();
    return activeId === chat && (conv?.conversation.id ?? null) === chat && (typeof source === "string" || source.current());
  };
  if (!inChat()) return;
  const selected = watchSelection();
  const request = ++latestOpen;
  const current = () => request === latestOpen && selected() && inChat();
  try {
    const id = typeof source === "string" ? source : await source.resolve();
    if (!current()) return;
    if (!id || !/^[0-9a-f]{32}$/.test(id)) throw new Error("not a delivered page");
    // `server`: the page runs on the project's own server, started for it (1.54.x), with no secret segment.
    const delegated = typeof source !== "string" && source.delegated;
    if (delegated && (!chat || !/^[0-9a-f]{32}$/.test(chat))) throw new Error("invalid chat");
    const route = delegated ? `/artifacts/${id}/delegated/${chat}` : `/artifacts/${id}/live`;
    const { url, server } = await api().host().request<{ url?: string; server?: boolean }>("POST", route);
    replacedLive(); // the host's one live page is now this one, not Artifacts' preview
    if (!current()) return;
    const page = url ? new URL(url) : null;
    if (!page || page.protocol !== "http:" || page.hostname !== "127.0.0.1" || !page.port || page.port === location.port)
      throw new Error("not a page address");
    runCommand("open-url", path ? livePath(page, path, !!server) : page.href);
  } catch {
    if (current()) toast(translate(appLang(), "The page could not be opened."));
  }
}

/**
 * A link to a server on this Mac that is not the chat's own (`http://127.0.0.1:8123/`, `localhost`, `[::1]`):
 * its path with query and fragment, else null. In a delivered page's card it names the project's own server,
 * which the job ran and stopped: the live preview serves the same files.
 */
export function loopbackPath(href: string | undefined): string | null {
  if (!href || !URL.canParse(href)) return null;
  const url = new URL(href);
  const local = url.hostname === "127.0.0.1" || url.hostname === "localhost" || url.hostname === "[::1]";
  if (url.protocol !== "http:" || !local || !url.port || url.port === location.port) return null;
  return url.pathname + url.search + url.hash;
}

/**
 * The live preview's address for `path`: its origin and secret first segment, or its origin alone when the page
 * runs on the project's own server (`server`); `/` is the page itself.
 */
export function livePath(page: URL, path: string, server = false): string {
  if (path === "/") return page.href;
  if (server) return `${page.origin}${path}`;
  const secret = page.pathname.split("/")[1] ?? "";
  return `${page.origin}/${secret}${path}`;
}

/**
 * Where an address goes when no Browser panel is there to take it: the default browser, through the shell
 * when there is one. Registered when this module loads, before any component's effect, so the panel's own
 * `open-url` (registered later) is always asked first, whatever the mount order.
 */
export function openOutside(url?: string) {
  if (!url) return;
  const native = shell();
  if (native) void native.openExternal(url);
  else window.open(url, "_blank", "noopener,noreferrer");
}
onCommand("open-url", openOutside);

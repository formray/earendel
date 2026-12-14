import { useSyncExternalStore, type ComponentType } from "react";
import { currentRoute, navigate } from "@/state/route";
import { openIn, type Tabs } from "@/state/tabs";

/** The app's own pages, each at `#/<name>`; a page takes the conversation's place beside the sidebar. */
export const PAGES = ["activity", "agents", "artifacts", "routines", "memory", "help"] as const;
export type PageName = (typeof PAGES)[number];

/** A page another area owns (6b's Capabilities and Connectors), given the address's argument (`#/<name>/<arg>`). */
export type RegisteredPage = ComponentType<{ arg?: string }>;

const registered = new Map<string, RegisteredPage>();
const listeners = new Set<() => void>();
const changed = () => listeners.forEach((cb) => cb());

/**
 * Shows `View` at `#/<name>` and `#/<name>/<arg>`, with Back, Esc and the tabs as for the app's own pages.
 * The owning area calls it once from a file `pages/registered.ts` imports; returns the function that removes it.
 */
export function registerPage(name: string, View: RegisteredPage): () => void {
  if (!/^[a-z]+$/.test(name) || isBuiltIn(name)) throw new Error(`a page cannot be named ${name}`);
  registered.set(name, View);
  changed();
  return () => {
    if (registered.get(name) === View) registered.delete(name);
    changed();
  };
}

export const registeredPage = (name: string): RegisteredPage | undefined => registered.get(name);

const isBuiltIn = (name: string): name is PageName => (PAGES as readonly string[]).includes(name);

/** One of the app's pages or a registered one. */
export const isPage = (name: string | undefined): name is string => !!name && (isBuiltIn(name) || registered.has(name));

const ADDRESS = /^#\/([a-z]+)(?:\/([^/]+))?\/?$/;

export function currentPage(): string | null {
  const [, name, arg] = ADDRESS.exec(location.hash) ?? [];
  // A built-in page takes no argument: `#/memory/x` is not the Memory page.
  return isPage(name) && (!arg || !isBuiltIn(name)) ? name : null;
}

/** The registered page's argument (`#/connectors/github` → `github`). */
export function currentPageArg(): string | undefined {
  const arg = currentPage() ? ADDRESS.exec(location.hash)?.[2] : undefined;
  return arg ? decodeURIComponent(arg) : undefined;
}

/** The last chat on screen before the pages: where Back returns, however the address changed. */
let lastChat: string | null = currentRoute();
window.addEventListener("hashchange", () => {
  if (!currentPage()) lastChat = currentRoute();
});

export function openPage(name: string, arg?: string) {
  if (!currentPage()) lastChat = currentRoute();
  location.hash = arg ? `#/${name}/${encodeURIComponent(arg)}` : `#/${name}`;
}

/**
 * The `open-page` command: `<name>` or `<name>/<arg>` (Settings › Connectors sends `connectors/github`).
 * Returns false for a name that is not a page, so the command passes to the handler registered before.
 */
export function openPageCommand(command?: string): boolean {
  const [name, arg] = (command ?? "").split("/", 2);
  if (!isPage(name) || (arg && isBuiltIn(name))) return false;
  openPage(name, arg || undefined);
  return true;
}

/** Back to the chat the pages were opened from, or a new chat. */
export const backToChat = () => navigate(lastChat);

/**
 * The chat to open after the address changed, or `keep` for the one already open: a page leaves the chat open
 * under it (its stream, and 6c's hidden panel with an unsaved edit), and Back to that same chat does not reload it.
 */
export function chatOnRoute(route: string | null, page: string | null, open: { activeId?: string | null; loaded: boolean }): string | null | "keep" {
  if (page || (open.loaded && open.activeId === route)) return "keep";
  return route;
}

/** The tabs after the address changed: a page leaves them as they are, so the tab keeps its chat for Back. */
export const tabsOnRoute = (tabs: Tabs, route: string | null, page: string | null): Tabs => (page ? tabs : openIn(tabs, route));

const subscribe = (cb: () => void) => {
  window.addEventListener("hashchange", cb);
  listeners.add(cb);
  return () => {
    window.removeEventListener("hashchange", cb);
    listeners.delete(cb);
  };
};

export const usePage = () => useSyncExternalStore(subscribe, currentPage);
/** Whether `name` is a page now: always for the app's own, once registered for another area's. */
export const usePageAvailable = (name: string) => useSyncExternalStore(subscribe, () => isPage(name));
export const usePageArg = () => useSyncExternalStore(subscribe, currentPageArg);

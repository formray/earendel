import { useEffect, useRef, useState, type ReactNode } from "react";
import { create } from "zustand";
import { DropdownMenu } from "radix-ui";
import { ArrowLeft, ArrowRight, Ellipsis, ExternalLink, Globe, RotateCw, X } from "lucide-react";
import type { BrowserState } from "@shell";
import { shell } from "@/frame/shell";
import { useT } from "@/i18n/i18n";
import { cx, IconButton, menuContent, MenuItem, SLID } from "@/kit";
import { browserUrl, frameSandbox, isLocalPage } from "./address";
import { stopLivePage } from "./delivered";
import { closePage, goBack, goForward, useBrowser, visit } from "./history";

/**
 * The Browser section (ChatBrowser.swift): ← → ↻, the address or search field, «…», ✕. Inside the
 * desktop shell the page is its native view laid over this section; in a plain browser tab, pages
 * on this Mac show in a frame and others open in a new tab.
 */
/**
 * The native view's last state, kept outside the panel: the view outlives the panel (a closed tab or another chat
 * only hides it), so a panel shown again names the page the view still holds (B12: the address came back empty).
 */
const useNative = create<{ state: BrowserState | null; asked: number }>(() => ({ state: null, asked: 0 }));
window.addEventListener("earendel:browser", ((e: CustomEvent<BrowserState>) => useNative.setState({ state: e.detail })) as EventListener);
// The view closed (✕, the person, or a preview replaced): the chrome shows no page any more.
window.addEventListener("earendel:browser-closed", () => useNative.setState({ state: null }));
let answered = 0;

/** The person opened the Browser (⌥⌘2, View › Browser): with no page, the address field takes the keys, as 0.5's. */
export function askAddress() {
  useNative.setState((s) => ({ asked: s.asked + 1 }));
}

export function BrowserPanel() {
  const native = shell()?.browser;
  const history = useBrowser();
  const { state, asked } = useNative();
  const [frameKey, setFrameKey] = useState(0);
  const url = native ? (state?.url ?? null) : history.url;

  const go = (to: string) => {
    if (native) void native.open(to);
    else useBrowser.setState((h) => visit(h, to));
  };
  const nav = {
    back: () => (native ? void native.back() : useBrowser.setState(goBack)),
    forward: () => (native ? void native.forward() : useBrowser.setState(goForward)),
    reload: () => (native ? void native.reload() : setFrameKey((k) => k + 1)),
    close: () => {
      if (native) void native.close();
      else useBrowser.setState(closePage());
      void stopLivePage();
    },
  };
  const canBack = native ? !!state?.canGoBack : history.back.length > 0;
  const canForward = native ? !!state?.canGoForward : history.forward.length > 0;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <Chrome url={url} canBack={canBack} canForward={canForward} loading={!!native && !!state?.loading} onGo={go} nav={nav} native={!!native} asked={asked} />
      {/* With no page the native view is gone or blank: the hint under its place says what to do (B12). */}
      <div className="min-h-0 flex-1">{native ? <NativeSlot>{!url && <Empty />}</NativeSlot> : url ? <Frame key={`${url}#${frameKey}`} url={url} /> : <Empty />}</div>
    </div>
  );
}

function Chrome({ url, canBack, canForward, loading, onGo, nav, native, asked }: {
  url: string | null;
  canBack: boolean;
  canForward: boolean;
  loading: boolean;
  onGo: (url: string) => void;
  nav: Record<"back" | "forward" | "reload" | "close", () => void>;
  native: boolean;
  asked: number;
}) {
  const t = useT();
  const [typed, setTyped] = useState(url ?? "");
  const [editing, setEditing] = useState(false);
  const shown = editing ? typed : (url ?? "");
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (asked === answered) return;
    answered = asked;
    if (!url) field.current?.focus();
    // Only the person's request: a page shown later or the panel mounting again leaves the focus where it is.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [asked]);
  return (
    <div className="flex h-9 shrink-0 items-center gap-0.5 border-b border-line px-1.5">
      <IconButton label={t("Back")} disabled={!canBack} onClick={nav.back}>
        <ArrowLeft size={15} />
      </IconButton>
      <IconButton label={t("Forward")} disabled={!canForward} onClick={nav.forward}>
        <ArrowRight size={15} />
      </IconButton>
      <IconButton label={t("Reload")} disabled={!url} onClick={nav.reload}>
        <RotateCw size={14} className={cx(loading && "animate-spin")} />
      </IconButton>
      <form
        className="mx-1 flex min-w-0 flex-1"
        onSubmit={(e) => {
          e.preventDefault();
          const to = browserUrl(typed);
          if (to) onGo(to);
          setEditing(false);
          (document.activeElement as HTMLElement | null)?.blur();
        }}
      >
        <input
          ref={field}
          value={shown}
          onFocus={(e) => {
            setTyped(url ?? "");
            setEditing(true);
            e.currentTarget.select();
          }}
          onBlur={() => setEditing(false)}
          onChange={(e) => setTyped(e.target.value)}
          placeholder={t("Address or search")}
          aria-label={t("Address or search")}
          spellCheck={false}
          className="h-7 min-w-0 flex-1 rounded-control border border-edge bg-bg px-2 text-small outline-none focus:border-accent"
        />
      </form>
      <DropdownMenu.Root>
        <DropdownMenu.Trigger asChild>
          <button type="button" aria-label={t("More")} title={t("More")} className="inline-flex h-7 w-7 items-center justify-center rounded-button text-muted hover:bg-panel hover:text-ink">
            <Ellipsis size={15} />
          </button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="end" sideOffset={4} className={menuContent}>
            <MenuItem disabled={!url} onSelect={() => url && window.open(url, "_blank", "noopener")}>
              <ExternalLink size={14} />
              {t("Open in a new browser tab")}
            </MenuItem>
            <CookieItems native={native} url={url} />
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
      <IconButton label={t("Close the page")} disabled={!url} onClick={nav.close}>
        <X size={15} />
      </IconButton>
    </div>
  );
}

/** «Import cookies from Chrome / Brave», this site or all: the shell reads them (macOS asks for the Keychain). */
function CookieItems({ native, url }: { native: boolean; url: string | null }) {
  const t = useT();
  const [said, setSaid] = useState<string | null>(null);
  const browser = shell()?.browser;
  const domain = url ? new URL(url).hostname : undefined;
  const run = async (from: "chrome" | "brave", site?: string) => {
    if (!browser) return;
    const said = await browser.importCookies(from, site).then(
      (n) => t("{n} cookies imported.", { n }),
      () => t("The cookies were not imported."),
    );
    setSaid(said);
  };
  return (
    <>
      <DropdownMenu.Separator className="my-1 h-px bg-line" />
      {(["chrome", "brave"] as const).map((from) => (
        <DropdownMenu.Sub key={from}>
          <DropdownMenu.SubTrigger disabled={!native} className="flex cursor-default items-center gap-2 rounded-control px-2 py-1.5 outline-none select-none data-[disabled]:opacity-45 data-[highlighted]:bg-panel">
            {from === "chrome" ? t("Import cookies from Chrome") : t("Import cookies from Brave")}
          </DropdownMenu.SubTrigger>
          <DropdownMenu.Portal>
            <DropdownMenu.SubContent className={menuContent}>
              <MenuItem disabled={!domain} onSelect={() => void run(from, domain)}>
                {domain ? t("Only {site}", { site: domain }) : t("Only this site")}
              </MenuItem>
              <MenuItem onSelect={() => void run(from)}>{t("Every site")}</MenuItem>
            </DropdownMenu.SubContent>
          </DropdownMenu.Portal>
        </DropdownMenu.Sub>
      ))}
      {!native && <p className="max-w-[240px] px-2 py-1 text-caption text-faint">{t("Cookies come in only inside the Earendel app.")}</p>}
      {said && <p className="max-w-[240px] px-2 py-1 text-caption text-muted">{said}</p>}
    </>
  );
}

/**
 * The native view's place: the shell lays it over this box and follows its size and the end of every slide (the
 * side panel slides in keeping its size, so nothing resizes: measured only at its start, the view stayed outside
 * the window, rc.4); hidden when the box goes.
 */
function NativeSlot({ children }: { children?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = box.current;
    const browser = shell()?.browser;
    if (!el || !browser) return;
    let hidden = false;
    const place = () => {
      // The native view is drawn above the page: while a window or a menu is open over the app (Settings, the
      // «…» menu here, a chat's menu) it steps aside, or it covers them (rc.11: Settings and this menu were hidden).
      hidden = overlayOpen();
      if (hidden) {
        void browser.setBounds(null);
        return;
      }
      const r = el.getBoundingClientRect();
      void browser.setBounds({ x: r.left, y: r.top, width: r.width, height: r.height });
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(el);
    const overlays = new MutationObserver(() => {
      if (overlayOpen() !== hidden) place();
    });
    overlays.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-state"] });
    window.addEventListener("resize", place);
    window.addEventListener(SLID, place);
    return () => {
      overlays.disconnect();
      observer.disconnect();
      window.removeEventListener("resize", place);
      window.removeEventListener(SLID, place);
      void browser.setBounds(null);
    };
  }, []);
  return (
    <div ref={box} className="h-full w-full">
      {children}
    </div>
  );
}

/** A window or menu open in a layer of its own (Radix portals, outside the app's root); tooltips do not count. */
function overlayOpen(): boolean {
  const root = document.getElementById("root");
  const open = document.querySelectorAll('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="menu"][data-state="open"], [role="listbox"][data-state="open"]');
  return Array.from(open).some((el) => !root?.contains(el));
}

function Frame({ url }: { url: string }) {
  const t = useT();
  if (!isLocalPage(url)) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center">
        <Globe size={22} className="text-faint" />
        <p className="max-w-xs text-small text-muted">{t("Outside the Earendel app this page opens in a new browser tab: sites refuse to be shown inside another page.")}</p>
        <a href={url} target="_blank" rel="noopener noreferrer" className="text-small text-accent underline-offset-2 hover:underline">
          {t("Open {url}", { url: url.length > 60 ? url.slice(0, 60) + "…" : url })}
        </a>
      </div>
    );
  }
  return <iframe title={t("Page")} src={url} className="h-full w-full border-0 bg-white" sandbox={frameSandbox(url, location.href)} allow="autoplay; clipboard-write" />;
}

function Empty() {
  const t = useT();
  return (
    <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center">
      <Globe size={22} className="text-faint" />
      <p className="max-w-xs text-small text-muted">{t("Type an address or a search. A web page Arc delivers in this chat opens here by itself.")}</p>
    </div>
  );
}

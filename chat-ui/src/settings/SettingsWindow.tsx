import { focusComposer } from "@/ui/composerFocus";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { ChevronRight, Search, X } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { onCommand } from "@/frame/shell";
import { cx, IconButton } from "@/kit";
import { AppearancePreview, PREVIEWED_PAGES } from "./AppearancePreview";
import { Footer } from "./Footer";
import { PAGES, SECTION_ICON } from "./pages/index";
import { setPref, usePref } from "./prefs";
import { breadcrumb, lastSection, paged, place, searchSettings, SECTIONS, SETTINGS_INDEX, settingsItem, type SectionId } from "./registry";

/** Where the window opens: a section (and subsection), or the row a search result or a menu names. */
export type SettingsTarget = { section?: string; sub?: number; item?: string };

/** Old page names (6a's first dialog, the sidebar and the menus) mapped to today's sections. */
const ALIASES: Record<string, SettingsTarget> = {
  profile: { section: "general", sub: 2 },
  archived: { section: "sessions", sub: 1 },
  about: { section: "diagnostics" },
  providers: { section: "models", sub: 1 },
};

export function targetOf(arg?: string): SettingsTarget {
  if (!arg) return {};
  return ALIASES[arg] ?? (SETTINGS_INDEX.some((i) => i.id === arg) ? { item: arg } : { section: arg });
}

/** Today's Settings window (SettingsWindow.swift): search and sections on the left, the page on the right. */
export function SettingsWindow({ target, onClose }: { target: SettingsTarget; onClose: () => void }) {
  const t = useT();
  const saved = usePref("settingsLastSection");
  const [at, setAt] = useState(() => start(target, saved));
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<string | null>(target.item ?? null);
  const searchRef = useRef<HTMLInputElement>(null);
  const pageRef = useRef<HTMLElement>(null);
  const results = useMemo(() => searchSettings(query, t), [query, t]);

  // A field saves when it is left; closing unmounts it without a blur, so the field being typed in is left first.
  const close = useCallback(() => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    onClose();
  }, [onClose]);
  // The presentation opens over the app (General › Redo, Help › Replay): this window gives way to it.
  useEffect(() => onCommand("onboarding", () => (close(), false)), [close]);
  // A page opened from here (Projects › Open…) comes to the front, as today's window did: this one closes.
  useEffect(() => onCommand("open-page", () => (close(), false)), [close]);
  // The Edit menu's Find (⌘F): the shell's menu takes the key before the page, so it arrives as a command,
  // not the keydown below (rc.12: Find did nothing in Settings).
  useEffect(
    () =>
      onCommand("find", () => {
        searchRef.current?.focus();
        searchRef.current?.select();
      }),
    [],
  );
  useEffect(() => {
    setPref("settingsLastSection", at.section);
    lastShown = at;
    pageRef.current?.scrollTo({ top: 0 });
  }, [at]);
  // Provider rows arrive after GET /cloud. Start the highlight when the row actually exists.
  useEffect(() => {
    const page = pageRef.current;
    if (!found || !page) return;
    const selector = `[data-setting="${CSS.escape(found)}"]`;
    let marked: HTMLElement | null = null;
    let timer: ReturnType<typeof setTimeout>;
    const reveal = () => {
      marked = page.querySelector<HTMLElement>(selector);
      if (!marked) return;
      observer.disconnect();
      marked.scrollIntoView({ block: "center" });
      marked.setAttribute("data-found", "true");
      timer = setTimeout(() => setFound(null), 1600);
    };
    const observer = new MutationObserver(reveal);
    observer.observe(page, { childList: true, subtree: true });
    reveal();
    return () => {
      observer.disconnect();
      clearTimeout(timer);
      marked?.removeAttribute("data-found");
    };
  }, [found, at]);

  const open = (id: string) => {
    const item = settingsItem(id);
    if (!item) return;
    setAt({ section: item.section, sub: item.sub });
    setFound(id);
    setQuery("");
  };

  const s = SECTIONS.find((x) => x.id === at.section)!;
  const Page = PAGES[at.section];
  return (
    <Dialog.Root open onOpenChange={(o) => !o && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/30" />
        <Dialog.Content
          // On the kit's dialog layer (overlay 40, panel 41): a confirmation opened from a page comes later in
          // the document, so it is drawn above the window; menus (50) above both.
          // Esc first ends what it is inside: a shortcut being recorded, then a search; only then the window.
          // Closed, the keyboard goes back to the chat's message box (the native Settings window gave it back
          // the same way), not to the button that opened it: typing right after Esc lands in the chat.
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            focusComposer();
          }}
          onEscapeKeyDown={(e) => {
            const at = document.activeElement;
            if (at?.matches("[data-recording], [data-clear-on-escape]") || (at === searchRef.current && query)) e.preventDefault();
          }}
          onKeyDown={(e) => {
            if ((e.metaKey || e.ctrlKey) && (e.key === "f" || e.key === "k")) {
              e.preventDefault();
              e.stopPropagation();
              searchRef.current?.focus();
              searchRef.current?.select();
            }
          }}
          className="fixed top-1/2 left-1/2 z-[41] flex h-[min(760px,calc(92vh/var(--ui-scale,1)))] w-[min(1040px,calc(96vw/var(--ui-scale,1)))] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-2xl border border-line bg-raised shadow-2xl outline-none"
        >
          <aside className="flex w-60 shrink-0 flex-col border-r border-line bg-panel">
            <Dialog.Title className="px-4 pt-4 pb-2 text-[15px] font-semibold">{t("Settings")}</Dialog.Title>
            <Dialog.Description className="sr-only">{t("Earendel's chat settings")}</Dialog.Description>
            <div className="px-3 pb-2">
              <label className="flex items-center gap-2 rounded-lg border border-edge bg-raised px-2 py-1.5 focus-within:outline-2 focus-within:outline-accent">
                <Search size={14} className="shrink-0 text-faint" />
                <input
                  ref={searchRef}
                  // A search box: no macOS completion bubble over the results (its Esc came before the window's).
                  autoComplete="off"
                  autoCorrect="off"
                  autoCapitalize="off"
                  spellCheck={false}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && results[0]) open(results[0].id);
                    if (e.key === "Escape" && query) {
                      e.stopPropagation();
                      setQuery("");
                    }
                  }}
                  placeholder={t("Search settings")}
                  aria-label={t("Search settings")}
                  className="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint"
                />
              </label>
            </div>
            <nav className="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2 pb-2" aria-label={t("Settings")}>
              {query.trim() ? (
                <SearchResults results={results} onOpen={open} />
              ) : (
                SECTIONS.map((x) => {
                  const Icon = SECTION_ICON[x.id];
                  const here = x.id === at.section;
                  return (
                    <div key={x.id}>
                      <button
                        type="button"
                        onClick={() => { setFound(null); setAt({ section: x.id, sub: 0 }); }}
                        aria-current={here && !paged(x) ? "page" : undefined}
                        className={cx("flex w-full items-center gap-2 rounded-lg border px-2 py-1.5 text-[13px]", here ? "border-edge bg-raised font-medium" : "border-transparent text-muted hover:bg-raised hover:text-ink")}
                      >
                        <Icon size={15} className="shrink-0" />
                        {t(x.title)}
                      </button>
                      {here && paged(x) && (
                        <div className="my-0.5 ml-[22px] border-l border-line pl-2">
                          {(x.menuOrder ?? x.subsections.map((_, i) => i)).map((i) => (
                            <button
                              key={i}
                              type="button"
                              onClick={() => { setFound(null); setAt({ section: x.id, sub: i }); }}
                              aria-current={at.sub === i ? "page" : undefined}
                              className={cx("block w-full truncate rounded-md px-2 py-1 text-left text-[12.5px]", at.sub === i ? "bg-accent-soft/50 font-medium text-ink" : "text-muted hover:bg-panel hover:text-ink")}
                            >
                              {t(x.subsections[i]!)}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </nav>
            <Footer />
          </aside>
          <section ref={pageRef} className="relative min-w-0 flex-1 overflow-y-auto px-8">
            <div className="sticky top-0 z-10 -mx-8 mb-3 bg-raised px-8 pt-4 pb-2">
             <div className="flex items-center gap-1 text-[12px] text-faint">
              {breadcrumb(at.section, at.sub).map((b, i, all) => (
                <span key={b} className="flex items-center gap-1">
                  {i > 0 && <ChevronRight size={12} />}
                  <span className={i === all.length - 1 ? "text-muted" : undefined}>{t(b)}</span>
                </span>
              ))}
              <span className="flex-1" />
              <Dialog.Close asChild>
                <IconButton label={t("Close")}>
                  <X size={16} />
                </IconButton>
              </Dialog.Close>
             </div>
              {/* Pinned with the breadcrumb, so it stays in sight while the choices under it change. */}
              {at.section === "appearance" && PREVIEWED_PAGES.includes(s.subsections[at.sub]!) && <AppearancePreview />}
            </div>
            <Page visit={at} targetItem={found} sub={at.sub} title={t(paged(s) ? s.subsections[at.sub]! : s.title)} summary={at.sub === 0 ? t(s.summary) : undefined} />
          </section>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/**
 * The subsection last shown, while the app runs (B8). 0.5's window (SettingsWindow.swift `select`) kept it as
 * long as the app ran and saved only the section; opened on that section again with no subsection named, it
 * came back on it.
 */
let lastShown: { section: SectionId; sub: number } | null = null;

function start(target: SettingsTarget, saved: string | null): { section: SectionId; sub: number } {
  const item = target.item ? settingsItem(target.item) : undefined;
  if (item) return { section: item.section, sub: item.sub };
  const section = lastSection(target.section ?? saved);
  const max = SECTIONS.find((s) => s.id === section)!.subsections.length - 1;
  const sub = target.sub ?? (lastShown?.section === section ? lastShown.sub : 0);
  return { section, sub: Math.min(Math.max(sub, 0), max) };
}

function SearchResults({ results, onOpen }: { results: ReturnType<typeof searchSettings>; onOpen: (id: string) => void }) {
  const t = useT();
  if (!results.length) return <p className="px-2 py-3 text-[12.5px] text-faint">{t("No results")}</p>;
  return (
    <ul>
      {results.map((r, i) => (
        <li key={r.id}>
          <button type="button" onClick={() => onOpen(r.id)} className={cx("w-full rounded-lg px-2 py-1.5 text-left hover:bg-raised", i === 0 && "bg-raised/60")}>
            <div className="truncate text-[13px] font-medium">{t(r.title)}</div>
            <div className="truncate text-[11.5px] text-faint">{place(r, t)}</div>
          </button>
        </li>
      ))}
    </ul>
  );
}

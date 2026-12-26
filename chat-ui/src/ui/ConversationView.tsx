import { ThemeOrb } from "./ThemeOrb";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { observeElementRect, useVirtualizer, type Virtualizer } from "@tanstack/react-virtual";
import { BookOpen, ArrowDown, FolderGit2, MessageCircleCheck, MessageCircleDashed, Plus, WifiOff, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { delegationTarget, RevealProgress } from "@/state/idleComposer";
import { msg, useT } from "@/i18n/i18n";
import { api, errorText, patchLocalConversation, toast, useStore } from "@/state/store";
import { tabCommands, useTabs } from "@/state/tabs";
import { visibleBranch } from "@/state/tree";
import { onCommand } from "@/frame/shell";
import { dragRegion, TopBar } from "@/frame/TopBar";
import { afterSlide, cx, IconButton, lockedWidth, NameDialog, Spinner, useSlideLock } from "@/kit";
import { COMPOSE_EVENT, Composer, FILES_EVENT } from "./Composer";
import { MessageView } from "./Message";
import { ChatControls } from "./ChatControls";
import { ChatMenu, ConfirmDelete } from "./Sidebar";
import { WorkspaceToggles } from "@/workspace/WorkspaceToggles";
import { chatProject, useProjectName } from "@/state/projects";
import { useChatWidth } from "./appearance";
import { useMarkRead } from "./markRead";
import { supports } from "@/state/supports";
import { isTemporary, saveTemporary, setTemporary, useTemporary } from "@/state/temporary";
import { OPEN_EXAMPLES } from "./TryArc";
import { BrandMark } from "./BrandMark";

export function ConversationView({ id }: { id: string | null }) {
  const t = useT();
  const conv = useStore((s) => (id && s.conv?.conversation.id === id ? s.conv.conversation : null));
  const error = useStore((s) => s.convError);
  const stream = useStore((s) => s.convStream);
  const [dragging, setDragging] = useState(false);
  // dragenter and dragleave come from the child the pointer enters or leaves (the next child's enter before the last
  // one's leave; WebKit gives no relatedTarget): the count of entered minus left is 0 once the drag is out.
  const depth = useRef(0);
  useEffect(() => {
    if (!dragging) return;
    // A drag that ends anywhere else (another panel, another app, Esc outside the chat) takes the overlay with it.
    const end = () => {
      depth.current = 0;
      setDragging(false);
    };
    // A safety net for a drag the web view ends with no event at all (Esc, a release outside the window: rc.1): while
    // a drag is over the window the browser repeats dragover every 350 ms or so, so 1 s with none means it is over.
    let quiet = window.setTimeout(end, 1000);
    const alive = () => {
      window.clearTimeout(quiet);
      quiet = window.setTimeout(end, 1000);
    };
    window.addEventListener("dragover", alive, true);
    window.addEventListener("dragenter", alive, true);
    window.addEventListener("drop", end, true);
    window.addEventListener("dragend", end, true);
    window.addEventListener("blur", end);
    return () => {
      window.clearTimeout(quiet);
      window.removeEventListener("dragover", alive, true);
      window.removeEventListener("dragenter", alive, true);
      window.removeEventListener("drop", end, true);
      window.removeEventListener("dragend", end, true);
      window.removeEventListener("blur", end);
    };
  }, [dragging]);
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const tabs = useTabs();
  // The messages and the composer keep their line breaks while the sidebar or the side panel slides.
  const frame = useRef<HTMLElement>(null);
  useSlideLock(frame);
  const loading = !!id && !conv && !error;
  // While a chat's history loads, its row in the list stands in for it: the title, its controls and its composer are
  // there at once (one can type, and send to the right chat), so switching chats never blinks the window's frame.
  const listed = useStore((s) => (loading && id ? (s.app.conversations[id] ?? null) : null));
  const head = conv ?? listed;
  const title = head ? head.title || t("New chat") : id ? "" : t("New chat");
  // The project the sidebar files it under: the one it names.
  const headProject = head ? chatProject(head) : null;
  // Today's temporary chat (1.39.0): the switch on a new chat, the marker in a temporary one.
  const canTemporary = useStore((s) => supports(s.system?.protocol, "temporary"));
  const temporaryOn = useTemporary((s) => s.on);
  const temporaryChat = isTemporary(head);
  const canSaveTemporary = useStore((s) => supports(s.system?.protocol, "save_temporary"));
  // View › Rename Session… and Delete Session… (N1.10): the shown chat's; with none shown, the next handler.
  const shown = !!head;
  useEffect(() => {
    const off = [
      onCommand("rename-session", () => (shown ? setRenaming(true) : false)),
      onCommand("delete-session", () => (shown ? setDeleting(true) : false)),
    ];
    return () => off.forEach((f) => f());
  }, [shown]);
  return (
    <main
      ref={frame}
      data-chat-canvas={id ? "conversation" : "welcome"}
      className="relative flex min-w-0 flex-1 flex-col"
      onDragEnter={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        depth.current += 1;
        setDragging(true);
      }}
      onDragOver={(e) => e.dataTransfer.types.includes("Files") && e.preventDefault()}
      onDragLeave={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        depth.current = Math.max(0, depth.current - 1);
        if (depth.current === 0) setDragging(false);
      }}
      onDrop={(e) => {
        depth.current = 0;
        setDragging(false);
        if (e.dataTransfer.files.length) {
          e.preventDefault();
          window.dispatchEvent(new CustomEvent(FILES_EVENT, { detail: Array.from(e.dataTransfer.files) }));
        }
      }}
    >
      <TopBar>
        {tabs.ids.length > 1 ? (
          <TabStrip />
        ) : (
          <h1 {...dragRegion} title={title} className="min-w-0 truncate text-[14px] font-medium">{title}</h1>
        )}
        {temporaryChat && (
          <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-dashed border-line px-1.5 py-0.5 text-[12px] text-muted" title={t("This chat won't appear in history and your messages will not be saved.")}>
            <MessageCircleDashed size={12} />
            {t("Temporary Chat")}
          </span>
        )}
        {headProject && <ProjectChip id={headProject} />}
        {id && conv && (stream === "retrying" || stream === "failed") && (
          <span className="ml-auto inline-flex items-center gap-1 text-[12px] text-warn" role="status">
            <WifiOff size={13} />
            {t("Reconnecting…")}
          </span>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          <WorkspaceToggles />
          {temporaryChat && canSaveTemporary && head && (
            <IconButton label={t("Save Chat")} onClick={() => void saveTemporary(head.id)}>
              <MessageCircleCheck size={16} />
            </IconButton>
          )}
          {!id && canTemporary && (
            <IconButton label={t("Temporary Chat")} aria-pressed={temporaryOn} onClick={() => setTemporary(!temporaryOn)} className={cx(temporaryOn && "bg-panel text-ink")}>
              <MessageCircleDashed size={16} />
            </IconButton>
          )}
          {head && <ChatControls conversation={head} />}
          <IconButton label={t("New tab")} onClick={tabCommands.newTab}>
            <Plus size={16} />
          </IconButton>
          {head && (
            <ChatMenu
              c={head}
              transcript
              onRename={() => setRenaming(true)}
              onDelete={() => setDeleting(true)}
              trigger="inline-flex h-8 w-8 items-center justify-center rounded-md text-muted hover:bg-panel hover:text-ink data-[state=open]:bg-panel"
            />
          )}
        </div>
        {renaming && head && (
          <NameDialog
            title={t("Rename the chat")}
            initial={head.title}
            onClose={() => setRenaming(false)}
            onSubmit={(title) => {
              setRenaming(false);
              patchLocalConversation(head.id, { title });
              api().patchConversation(head.id, { title }).catch((e) => toast(errorText(e)));
            }}
          />
        )}
        {deleting && head && <ConfirmDelete c={head} onClose={() => setDeleting(false)} />}
      </TopBar>
      {error ? (
        <div className="flex flex-1 items-center justify-center text-[13.5px] text-muted">{error === "not_found" ? t("This chat does not exist any more.") : error}</div>
      ) : loading ? (
        // Shown only if the history is slow to come (a local one comes before it would show): no spinner blink.
        <div className="flex flex-1 items-center justify-center text-muted">
          <span className="appear-late">
            <Spinner />
          </span>
        </div>
      ) : id && conv ? (
        <Messages id={id} />
      ) : (
        <Welcome temporary={!id && canTemporary && temporaryOn} />
      )}
      {!error && (!loading || listed) && <Composer key={id ?? "new"} conversation={head} />}
      {dragging && (
        <div className="pointer-events-none absolute inset-2 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-accent bg-accent-soft/70 text-[14px] font-medium text-accent">
          {t("Drop files to attach them")}
        </div>
      )}
    </main>
  );
}

/** Today's session tabs: one per open chat, the current one raised, × on each. */
function TabStrip() {
  const t = useT();
  const tabs = useTabs();
  const titles = useStore((s) => s.app.conversations);
  // A temporary chat is never listed: its title is the one this page holds.
  const temporaryTitles = useTemporary((s) => s.live);
  return (
    <div {...dragRegion} role="tablist" aria-label={t("Open chats")} className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
      {tabs.ids.map((cid, i) => {
        const title = cid ? titles[cid]?.title || temporaryTitles[cid] || t("New chat") : t("New chat");
        const active = i === tabs.active;
        return (
          <div key={`${cid ?? "new"}-${i}`} className={cx("group/tab flex h-8 max-w-52 min-w-24 shrink items-center rounded-md border text-[12.5px]", active ? "border-line bg-raised text-ink shadow-sm" : "border-transparent text-muted hover:bg-panel")}>
            <button type="button" role="tab" aria-selected={active} onClick={() => tabCommands.select(i)} title={title} className="min-w-0 flex-1 truncate px-2.5 text-left">
              {title}
            </button>
            <button type="button" aria-label={t("Close {name}", { name: title })} onClick={() => tabCommands.close(i)} className={cx("mr-1 inline-flex h-5 w-5 shrink-0 items-center justify-center rounded text-faint hover:bg-panel hover:text-ink", !active && "opacity-0 group-hover/tab:opacity-100")}>
              <X size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}

function Welcome({ temporary }: { temporary: boolean }) {
  const t = useT();
  const system = useStore((s) => s.system);
  const notReady = system && (!system.ready.engine || !system.ready.models);
  return (
    // A short window (800×600, or zoomed in) scrolls the welcome itself: the composer stays inside the window, and
    // the safe centring never clips the mark at the top (check-layout's «page taller than the window», rc.4).
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center-safe overflow-y-auto px-6 py-4 text-center">
      <ThemeOrb place="welcome"><BrandMark size={44} className="mb-4" /></ThemeOrb>
      <h2 className="text-[22px] font-semibold tracking-tight">{temporary ? t("Temporary Chat") : t("What shall we build?")}</h2>
      <p className="mt-2 max-w-md text-[13.5px] text-muted">
        {temporary ? t("This chat won't appear in history and your messages will not be saved.") : t("Arc answers here, works on projects on this Mac, and asks before it runs anything you should see.")}
      </p>
      {notReady && (
        <p className="mt-4 max-w-md rounded-lg border border-warn/40 bg-warn/10 px-3 py-2 text-[12.5px] text-warn" role="status">
          {system.reasons.includes("engine_unreachable") ? t("The model engine is not running yet: Arc cannot answer until it starts.") : t("No model is ready yet: Arc cannot answer until one is.")}
        </p>
      )}
      {!temporary && <Suggested />}
    </div>
  );
}

/** 0.5's suggested prompts (setup's pin_chat_models: the same three in each language). */
const SUGGESTED = [
  { title: msg("Summarize a text"), detail: msg("in a few sentences"), prompt: msg("Summarize, in a few sentences, whatever I paste.") },
  { title: msg("Search the web"), detail: msg("and give me the point"), prompt: msg("Search the web and give me only the point, in one sentence.") },
  { title: msg("Make a note"), detail: msg("I can download"), prompt: msg("Create a short note, with a title and three lines.") },
];

/** A new chat's «Suggested» (6c, rc.1 1.1, as 0.5): a click puts the prompt in the composer, to edit or send. */
function Suggested() {
  const t = useT();
  return (
    <div className="@container mt-6 w-full max-w-xl text-left">
      <div className="mb-1.5 flex flex-wrap items-center justify-between gap-x-3 px-1 text-[12px] font-medium">
        <h3 className="text-faint">{t("Suggested")}</h3>
        <button type="button" aria-haspopup="dialog" className="focus-ring inline-flex items-center gap-1.5 rounded-md text-muted hover:text-ink"
          onClick={() => window.dispatchEvent(new Event(OPEN_EXAMPLES))}>
          <BookOpen size={14} aria-hidden />{t("Try with Arc")}
        </button>
      </div>
      <section aria-label={t("Suggested")} className="grid gap-2 @lg:grid-cols-3">
        {SUGGESTED.map((s) => (
          <button
            key={s.title}
            type="button"
            onClick={() => window.dispatchEvent(new CustomEvent(COMPOSE_EVENT, { detail: t(s.prompt) }))}
            className="rounded-xl border border-edge bg-raised px-3 py-2 text-left hover:bg-panel"
          >
            <span className="block text-[13px] font-medium text-ink">{t(s.title)}</span>
            <span className="block text-[12px] text-faint">{t(s.detail)}</span>
          </button>
        ))}
      </section>
    </div>
  );
}

// The list's size, as TanStack reads it, but held while the sidebar, the side panel or the terminal slides: the
// list is drawn again once, at the end, not on each of the slide's frames.
function calmRect(instance: Virtualizer<HTMLDivElement, Element>, cb: Parameters<typeof observeElementRect>[1]) {
  let wait = () => {};
  const off = observeElementRect(instance, (rect) => {
    wait();
    wait = afterSlide(() => cb(rect));
  });
  return () => {
    wait();
    off?.();
  };
}

function Messages({ id }: { id: string }) {
  const t = useT();
  const ids = useStore(useShallow((s) => (s.conv ? visibleBranch(s.conv.messages, s.conv.conversation.current_message_id).map((m) => m.id) : [])));
  const lastSize = useStore((s) => {
    const last = ids[ids.length - 1];
    const m = last ? s.conv?.messages[last] : undefined;
    return m ? m.parts.length + ":" + m.parts.reduce((n, p) => n + ("text" in p ? p.text.length : 1), 0) + ":" + m.status : "";
  });
  const width = useChatWidth();
  const scroller = useRef<HTMLDivElement>(null);
  const [atBottom, setAtBottom] = useState(true);
  const [flash, setFlash] = useState<string | null>(null);
  const stick = useRef(true);
  // What was there when the chat opened is drawn as is; a message that comes after fades in once (the list is
  // remounted for each chat: it is not drawn while the next one loads). Once faded it joins the set, so a row the
  // list draws again on scrolling back does not fade a second time.
  const [shown] = useState(() => new Set(ids));
  // TanStack Virtual keeps mutable state the React Compiler cannot memoize: it skips this component on
  // purpose, and the rows re-render through the store's selectors above.
  // eslint-disable-next-line react-hooks/incompatible-library
  const v = useVirtualizer({
    count: ids.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => 160,
    overscan: 6,
    getItemKey: (i) => ids[i]!,
    observeElementRect: calmRect,
  });

  // Read on open, on focus and when something new arrives on screen (1.11; the host's archive, B.6).
  useMarkRead(useStore((s) => s.conv?.conversation));

  // Open at the bottom; follow new text while the person is at the bottom.
  useLayoutEffect(() => {
    stick.current = true;
    if (ids.length) v.scrollToIndex(ids.length - 1, { align: "end" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  // Rows are measured after they render (a queued answer, a card): follow the measured height too.
  const total = v.getTotalSize();
  useLayoutEffect(() => {
    if (!stick.current) return;
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lastSize, ids.length, total]);

  useEffect(() => {
    const go = (e: Event) => {
      const mid = (e as CustomEvent<string>).detail;
      const i = ids.indexOf(mid);
      if (i >= 0) {
        stick.current = false;
        v.scrollToIndex(i, { align: "start" });
        // Rows above are measured as they render: once more after they settle, so the hit is at the top.
        requestAnimationFrame(() => requestAnimationFrame(() => {
          if (!scroller.current) return;
          if (e instanceof RevealProgress) {
            const message = Array.from(scroller.current.querySelectorAll<HTMLElement>("[data-message-id]"))
              .find(row => row.dataset.messageId === mid);
            const target = message && delegationTarget(message);
            if (target) {
              target.focus.focus({ preventScroll: true });
              target.focus.scrollIntoView({ block: "center", inline: "nearest" });
              // Keep the entire request in view when it fits. On a shorter
              // screen, make the two choices visible even for a long brief.
              if (target.watch !== target.focus) target.watch.scrollIntoView({ block: "nearest", inline: "nearest" });
              return;
            }
          }
          v.scrollToIndex(i, { align: "start" });
        }));
        setFlash(mid);
        window.setTimeout(() => setFlash((f) => (f === mid ? null : f)), 1800);
      }
    };
    window.addEventListener("earendel:reveal", go);
    return () => window.removeEventListener("earendel:reveal", go);
  }, [ids, v]);

  return (
    <div className="relative min-h-0 flex-1">
      <div
        ref={scroller}
        className="h-full overflow-y-auto"
        onScroll={(e) => {
          const el = e.currentTarget;
          const bottom = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
          stick.current = bottom;
          setAtBottom(bottom);
        }}
      >
        <div className="relative mx-auto w-full px-6" style={{ height: v.getTotalSize() + 24, maxWidth: lockedWidth(width) }}>
          {v.getVirtualItems().map((row) => (
            <div
              key={row.key}
              data-index={row.index}
              ref={v.measureElement}
              className={cx("absolute top-0 right-6 left-6 rounded-xl transition-colors duration-(--motion-reveal)", flash === ids[row.index] ? "bg-accent-soft" : "bg-transparent", !shown.has(ids[row.index]!) && "arrive")}
              onAnimationEnd={(e) => e.animationName === "fade-in" && e.target === e.currentTarget && shown.add(ids[row.index]!)}
              style={{ transform: `translateY(${row.start + 16}px)` }}
            >
              <MessageView id={ids[row.index]!} />
            </div>
          ))}
        </div>
        {!ids.length && <p className="py-10 text-center text-[13px] text-faint">{t("No messages yet.")}</p>}
      </div>
      <button
        type="button"
        onClick={() => {
          stick.current = true;
          const el = scroller.current;
          if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
        }}
        aria-label={t("Scroll to the latest message")}
        className={cx(
          "absolute bottom-3 left-1/2 inline-flex h-8 w-8 -translate-x-1/2 items-center justify-center rounded-full border border-edge bg-raised text-muted shadow transition-opacity hover:text-ink",
          atBottom ? "pointer-events-none opacity-0" : "opacity-100",
        )}
      >
        <ArrowDown size={15} />
      </button>
    </div>
  );
}

/** The chat header's project chip: the name the project shows in the sidebar (a rename included). */
function ProjectChip({ id }: { id: string }) {
  const name = useProjectName()(id);
  return (
    <span title={name} className="inline-flex max-w-[min(28%,14rem)] shrink-0 items-center gap-1 rounded-md bg-accent-soft px-1.5 py-0.5 text-[12px] text-accent">
      <FolderGit2 size={12} className="shrink-0" aria-hidden />
      <span className="truncate">{name}</span>
    </span>
  );
}

import { useEffect, useState, type ReactNode } from "react";
import { DropdownMenu } from "radix-ui";
import { AppWindow, BadgeCheck, CircleAlert, Copy, Eye, FileText, FolderSearch, Globe, Image as ImageIcon, MoreHorizontal, Package, Search, ShieldAlert } from "lucide-react";
import { ApiError } from "@/api/client";
import { useLang, useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { api, useStore } from "@/state/store";
import { Badge, Chips, cx, EmptyState, List, menuContent, MenuItem, Notice, Spinner, Tip } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { shell } from "@/frame/shell";
import { artifactsApi, type Artifact, type ArtifactKind } from "./api";
import { showPage, whenChatShown } from "@/workspace/browser/delivered";
import { openSection } from "@/workspace/store";
import { showLive } from "./live";
import { counts, day, desktopFailure, filterArtifacts, FILTERS, kindName, liveAddress, size, verificationLabel, type Filter } from "./model";
import { Preview } from "./Preview";
import { backToChat } from "../route";

const ICONS: Record<ArtifactKind, ReactNode> = {
  program: <Package size={18} />,
  file: <FileText size={18} />,
  image: <ImageIcon size={18} />,
  document: <FileText size={18} />,
  web: <Globe size={18} />,
};

/**
 * What Arc delivered across chats (ArtifactsPage.swift): tabs with counts, a search, a preview beside the
 * list, and the link back to each chat. The verification label is the host's; the page decides nothing.
 */
export function ArtifactsPage() {
  const t = useT();
  const lang = useLang();
  const [host] = useState(() => artifactsApi(api()));
  /** `undefined` while loading, `null` when the host has no such route. */
  const [rows, setRows] = useState<Artifact[] | null | undefined>(undefined);
  const [failed, setFailed] = useState(false);
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const [previewId, setPreviewId] = useState<string | null>(null);
  const [status, setStatus] = useState<{ text: string; tone: "plain" | "bad" } | null>(null);

  useEffect(() => {
    host.list().then(
      (list) => setRows(list),
      (e) => (e instanceof ApiError && e.status === 404 ? setRows(null) : setFailed(true)),
    );
  }, [host]);

  const all = rows ?? [];
  const shown = filterArtifacts(all, filter, query, lang);
  const tally = counts(all, query, lang);
  const preview = all.find((r) => r.id === previewId) ?? null;
  const bridge = shell();

  const act = async (action: "open" | "reveal", row: Artifact) => {
    if (!bridge) return;
    setStatus(null);
    try {
      await (action === "open" ? bridge.openPath(row.path) : bridge.revealInFinder(row.path));
    } catch {
      setStatus({ tone: "bad", text: action === "open" ? t("No app opens {name}.", { name: row.name }) : t("{name} is no longer where Arc delivered it.", { name: row.name }) });
    }
  };
  const copy = async (row: Artifact) => {
    setStatus({ tone: "plain", text: t("Copying {name} to the Desktop…", { name: row.name }) });
    try {
      const r = await host.desktop(row.id);
      setStatus(r.saved && r.name ? { tone: "plain", text: t("Copied to the Desktop as “{name}”.", { name: r.name }) } : { tone: "bad", text: desktopFailure(lang, r.reason, row.name) });
    } catch (e) {
      setStatus({ tone: "bad", text: desktopFailure(lang, e instanceof ApiError ? e.code : undefined, row.name) });
    }
  };
  const live = async (row: Artifact) => {
    try {
      const url = liveAddress((await host.live(row.id)).url, location.port);
      if (!url) throw new Error("live address");
      // The shell's isolated browser view, with its console, in the Browser panel. A plain browser shows it in
      // the panel's frame, never over this page: the panel's ✕ stops the server, which no other tab would do.
      const show = () => {
        if (bridge) {
          showLive(url, host.stopLive);
          openSection("browser"); // not the person's ⌥⌘2: the address field keeps no focus for the page coming
          void bridge.browser.open(url, { console: true }).catch(() => undefined);
        } else showPage(url);
      };
      // A page hides the panel, so the preview goes beside a chat: the page's own (B9), once it is shown and the
      // Browser of the chat before has closed; the chat that was open when the page's chat is gone.
      const own = row.chat_id && useStore.getState().app.conversations[row.chat_id] ? row.chat_id : null;
      if (own) {
        navigate(own);
        whenChatShown(own, show);
      } else {
        backToChat();
        show();
      }
    } catch {
      setStatus({ tone: "bad", text: t("Live preview not available for {name}.", { name: row.name }) });
    }
  };

  return (
    <PageFrame
      onBack={backToChat}
      title={t("Artifacts")}
      wide
      actions={
        <label className="relative flex items-center">
          <Search size={14} className="pointer-events-none absolute left-2.5 text-faint" />
          <input
            autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("Search artifacts…")}
            aria-label={t("Search artifacts…")}
            className="h-8 w-56 rounded-lg border border-edge bg-bg pr-2.5 pl-8 text-[13px] outline-none focus:border-accent"
          />
        </label>
      }
      aside={preview && <Preview key={preview.id} row={preview} host={host} onClose={() => setPreviewId(null)} onLive={() => void live(preview)} />}
    >
      <p className="mb-4 text-[13.5px] text-muted">{t("What Arc delivered in your chats: programs, files, images, documents and web pages.")}</p>
      {rows !== null && (
        <div className="mb-4">
          <Chips label={t("Kind")} value={filter} onChange={setFilter} options={FILTERS.map((f) => ({ id: f.id, label: t(f.label), count: tally[f.id] }))} />
        </div>
      )}
      {status && <Notice tone={status.tone}>{status.text}</Notice>}
      {failed ? (
        <Notice>{t("The artifacts cannot be read from Earendel. Try again shortly.")}</Notice>
      ) : rows === undefined ? (
        <p className="appear-late flex items-center gap-2 py-6 text-[13px] text-muted">
          <Spinner />
          {t("Loading…")}
        </p>
      ) : rows === null ? (
        <EmptyState icon={<CircleAlert size={22} />} title={t("Page not available")}>
          {t("This version of Earendel does not list artifacts.")}
        </EmptyState>
      ) : !all.length ? (
        <EmptyState icon={<Package size={22} />} title={t("No artifacts yet")}>
          {t("When Arc delivers a job, the programs, files, images, documents and web pages it made appear here, with the link to the chat.")}
        </EmptyState>
      ) : !shown.length ? (
        <EmptyState icon={<Search size={22} />} title={t("No results")}>
          {t("No artifact matches this search or filter.")}
        </EmptyState>
      ) : (
        <List label={t("Artifacts")}>
          {shown.map((r) => (
            <Row
              key={r.id}
              row={r}
              selected={r.id === previewId}
              onPreview={() => r.preview && setPreviewId(r.id)}
              onOpen={bridge ? () => void act("open", r) : undefined}
              onReveal={bridge ? () => void act("reveal", r) : undefined}
              onDesktop={() => void copy(r)}
            />
          ))}
        </List>
      )}
    </PageFrame>
  );
}

function Row({ row, selected, onPreview, onOpen, onReveal, onDesktop }: { row: Artifact; selected: boolean; onPreview: () => void; onOpen?: () => void; onReveal?: () => void; onDesktop: () => void }) {
  const t = useT();
  const lang = useLang();
  const verified = !!row.verification?.verified;
  const source = [row.project, row.chat_title].filter(Boolean).join(" · ");
  return (
    <li
      className={cx("group flex cursor-default items-center gap-3 px-4 py-3", selected ? "bg-accent-soft/50" : "hover:bg-panel/60")}
      onClick={onPreview}
      onDoubleClick={onOpen}
    >
      <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-panel text-muted">{ICONS[row.kind] ?? ICONS.file}</span>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="truncate text-[13.5px] font-medium">{row.name}</span>
          <Tip text={row.verification?.detail || verificationLabel(lang, row)}>
            <span>
              <Badge tone={verified ? "ok" : "warn"}>
                {verified ? <BadgeCheck size={12} /> : <ShieldAlert size={12} />}
                {verificationLabel(lang, row)}
              </Badge>
            </span>
          </Tip>
        </div>
        <p className="truncate text-[12px] text-faint">{[kindName(lang, row.kind), size(lang, row.size), day(lang, row.modified)].join(" · ")}</p>
        {source &&
          (row.chat_id ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                navigate(row.chat_id!);
              }}
              aria-label={t("Open the chat {name}", { name: source })}
              className="block max-w-full truncate text-left text-[12px] text-accent hover:underline"
            >
              {source}
            </button>
          ) : (
            <Tip text={t("The chat is no longer there.")}>
              <span className="block truncate text-[12px] text-faint">{source}</span>
            </Tip>
          ))}
      </div>
      <DropdownMenu.Root>
        <DropdownMenu.Trigger asChild>
          <button
            type="button"
            aria-label={t("Actions for {name}", { name: row.name })}
            onClick={(e) => e.stopPropagation()}
            className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-faint opacity-0 group-hover:opacity-100 hover:bg-panel hover:text-ink focus:opacity-100 data-[state=open]:opacity-100"
          >
            <MoreHorizontal size={16} />
          </button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="end" className={menuContent} onClick={(e) => e.stopPropagation()}>
            <MenuItem onSelect={onPreview} disabled={!row.preview}>
              <Eye size={15} />
              {row.preview ? t("Preview") : t("No preview for this kind")}
            </MenuItem>
            {onOpen && (
              <MenuItem onSelect={onOpen}>
                <AppWindow size={15} />
                {row.kind === "program" ? t("Open the program") : t("Open")}
              </MenuItem>
            )}
            {onReveal && (
              <MenuItem onSelect={onReveal}>
                <FolderSearch size={15} />
                {t("Show in Finder")}
              </MenuItem>
            )}
            <MenuItem onSelect={onDesktop}>
              <Copy size={15} />
              {t("Copy to the Desktop")}
            </MenuItem>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </li>
  );
}

import { useState } from "react";
import { Dialog, Popover } from "radix-ui";
import { X } from "lucide-react";
import { runCommand } from "@/frame/shell";
import { openLink } from "@/settings/shell";
import { useT } from "@/i18n/i18n";
import { navigate } from "@/state/route";
import { displayTitle, type AnswerSource } from "@/state/sources";
import { AttachmentPreview } from "./FileCard";
import { Markdown } from "./Markdown";
import { cx, IconButton } from "./common";

/**
 * Today's citations (Markdown/SourceToken.svelte, Source.svelte, Citations.svelte), on 0.6.0's sources: a `[n]` is a
 * small chip with the source's title, `[n, m]` the first title and «+1» opening the others; under the answer a
 * «N Sources» button lists them by number. A source with the passages the model read (1.45.0) opens today's citation
 * dialog (CitationModal.svelte); one without opens itself: a chat that chat, a file as its card does (the side panel,
 * else a preview here).
 */
function useOpenSource() {
  const [file, setFile] = useState<string | null>(null);
  const [read, setRead] = useState<AnswerSource | null>(null);
  const target = (s: AnswerSource) => {
    if (s.kind === "chat" && s.conversation_id) navigate(s.conversation_id);
    // A web page the turn read (1.49.0) opens in the person's browser, as today's citation links to its address.
    else if (s.kind === "web" && s.url) openLink(s.url);
    else if (
      s.kind === "file" &&
      s.attachment_id &&
      !runCommand("open-attachment", s.attachment_id)
    )
      setFile(s.attachment_id);
  };
  const open = (s: AnswerSource) =>
    s.passages?.length ? setRead(s) : target(s);
  return {
    open,
    preview: (
      <>
        {read && (
          <CitationDialog
            s={read}
            onClose={() => setRead(null)}
            onOpen={(s) => (setRead(null), target(s))}
          />
        )}
        {file && <AttachmentPreview id={file} onClose={() => setFile(null)} />}
      </>
    ),
  };
}

// Today's CONTENT_PREVIEW_LIMIT: a longer passage shows this much until «Show all».
const PREVIEW_LIMIT = 10_000;

function Passage({ text }: { text: string }) {
  const t = useT();
  const [all, setAll] = useState(false);
  const raw = text.trim().replace(/\n\n+/g, "\n\n");
  const cut = !all && raw.length > PREVIEW_LIMIT;
  return (
    <div className="flex flex-col gap-1">
      <div className="text-[12.5px] text-muted">{t("Content")}</div>
      <div className="text-[13px]">
        <Markdown text={cut ? raw.slice(0, PREVIEW_LIMIT) : raw} />
      </div>
      {cut && (
        <button
          type="button"
          onClick={() => setAll(true)}
          className="w-fit text-[12px] text-faint transition hover:text-ink"
        >
          {t("Show all ({count} characters)", {
            count: raw.length.toLocaleString(),
          })}
        </button>
      )}
    </div>
  );
}

/** What the model read from one source, in order; the title opens the source itself. */
function CitationDialog({
  s,
  onClose,
  onOpen,
}: {
  s: AnswerSource;
  onClose: () => void;
  onOpen: (s: AnswerSource) => void;
}) {
  const t = useT();
  const opens =
    (s.kind === "chat" && !!s.conversation_id) ||
    (s.kind === "file" && !!s.attachment_id) ||
    (s.kind === "web" && !!s.url);
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/40" />
        <Dialog.Content
          // The dialog itself takes the focus, as today's modal: no ring on the title the moment it opens.
          onOpenAutoFocus={(e) => (
            e.preventDefault(),
            (e.currentTarget as HTMLElement).focus()
          )}
          className="fixed left-1/2 top-1/2 z-[41] flex max-h-[calc(85vh/var(--ui-scale,1))] w-[min(42rem,calc(100vw/var(--ui-scale,1)-3rem))] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-line bg-raised shadow-2xl outline-none"
        >
          <div className="flex items-center gap-2 px-4.5 pb-2 pt-3">
            <Dialog.Title className="min-w-0 flex-1 text-[13.5px] font-medium">
              {opens ? (
                <button
                  type="button"
                  title={s.kind === "chat" ? t("Open chat") : s.kind === "web" ? t("Open page") : t("Open file")}
                  onClick={() => onOpen(s)}
                  className="max-w-full truncate text-left underline transition hover:text-muted"
                >
                  {s.title}
                </button>
              ) : (
                <span className="block truncate">{s.title}</span>
              )}
            </Dialog.Title>
            <Dialog.Description className="sr-only">
              {t("What Arc read from this source")}
            </Dialog.Description>
            <Dialog.Close asChild>
              <IconButton label={t("Close")}>
                <X size={16} />
              </IconButton>
            </Dialog.Close>
          </div>
          <div className="flex min-h-0 flex-col gap-3 overflow-y-auto px-5 pb-5">
            {s.passages!.map((p, i) => (
              <Passage key={i} text={p} />
            ))}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

const chip =
  "inline-flex w-fit max-w-60 translate-y-[2px] items-center rounded-xl bg-panel px-2 py-0.5 align-baseline text-[10px] leading-normal text-muted transition hover:text-ink";

function SourceButton({
  s,
  onOpen,
}: {
  s: AnswerSource;
  onOpen: (s: AnswerSource) => void;
}) {
  const t = useT();
  return (
    <button
      type="button"
      aria-label={t("View source: {title}", { title: s.title })}
      title={s.title}
      className={chip}
      onClick={() => onOpen(s)}
    >
      <span className="truncate">{displayTitle(s.title)}</span>
    </button>
  );
}

/** A `[n]` in the answer's text. */
export function SourceChip({
  ids,
  sources,
}: {
  ids: number[];
  sources: AnswerSource[];
}) {
  const t = useT();
  const { open, preview } = useOpenSource();
  // Each number names every source under it: one, or two in an imported answer that shared a number.
  const named = ids.flatMap((n) => sources.filter((s) => s.index === n));
  if (!named.length) return null;
  if (named.length === 1)
    return (
      <>
        <SourceButton s={named[0]!} onOpen={open} />
        {preview}
      </>
    );
  const first = named[0]!;
  return (
    <>
      <Popover.Root>
        <Popover.Trigger asChild>
          <button
            type="button"
            aria-label={t("{title} +{count} more sources", {
              title: displayTitle(first.title),
              count: named.length - 1,
            })}
            className={chip}
          >
            <span className="truncate">
              {displayTitle(first.title)}{" "}
              <span className="text-faint">+{named.length - 1}</span>
            </span>
          </button>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="start"
            sideOffset={6}
            className="z-50 flex flex-col gap-1 rounded-xl border border-line bg-raised p-1 shadow-lg"
          >
            {named.map((s, i) => (
              <SourceButton key={i} s={s} onOpen={open} />
            ))}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
      {preview}
    </>
  );
}

/** Under the answer: «N Sources», and the numbered list it opens. */
export function SourcesRow({
  sources,
  messageId,
}: {
  sources: AnswerSource[];
  messageId: string;
}) {
  const t = useT();
  const [shown, setShown] = useState(false);
  const { open, preview } = useOpenSource();
  if (!sources.length) return null;
  const n = sources.length;
  return (
    <div className="py-1">
      <button
        type="button"
        aria-expanded={shown}
        aria-label={
          n === 1
            ? t("Toggle 1 source")
            : t("Toggle {count} sources", { count: n })
        }
        onClick={() => setShown(!shown)}
        className="flex h-8 items-center gap-1 rounded-full border border-edge px-3.5 text-[12px] text-muted transition hover:bg-panel hover:text-ink"
      >
        {n === 1 ? t("1 Source") : t("{count} Sources", { count: n })}
      </button>
      {shown && (
        <div className="flex flex-col gap-2 py-1.5 text-[12px]">
          {sources.map((s, i) => (
            <button
              key={i}
              id={`source-${messageId}-${i + 1}`}
              type="button"
              aria-label={t("View source: {title}", { title: s.title })}
              onClick={() => open(s)}
              className={cx(
                "flex items-center gap-1.5 text-left text-muted",
                (s.kind === "chat" || s.kind === "file" || s.kind === "web") && "hover:text-ink",
              )}
            >
              <span className="rounded-md bg-panel px-1">{s.index}</span>
              <span className="min-w-0 flex-1 truncate">{s.title}</span>
            </button>
          ))}
        </div>
      )}
      {preview}
    </div>
  );
}

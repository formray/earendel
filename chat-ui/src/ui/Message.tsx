import { Fragment, memo, useEffect, useRef, useState } from "react";
import { DropdownMenu, Popover } from "radix-ui";
import { AlertTriangle, Box, Check, ChevronLeft, ChevronRight, Clock3, Copy, Database, FileCode2, FileText, Folder, GitBranch, Globe, Info, ListChecks, MessagesSquare, MoreHorizontal, Pencil, RotateCcw, StepForward, ThumbsDown, ThumbsUp, Wrench, X } from "lucide-react";
import type { Message, Part, Rating as RatingValue, ReasoningUsed, Reference } from "@/contract";
import { newId } from "@/api/client";
import { levelName, plural, useLang, useT } from "@/i18n/i18n";
import { groupParts, toolLabel, toolsDone, type Block } from "@/state/blocks";
import { delegatedTools, delegation, delegationCall, receipt } from "@/state/delegation";
import { ConnectorActivity, DelegationCard } from "./Delegation";
import { delegationTarget, useProposalOpener } from "@/state/idleComposer";
import { navigate } from "@/state/route";
import { isAutomaticResume } from "@/state/restart";
import { chatTurnModel } from "@/state/turnModel";
import { api, CLIENT_ID, errorText, patchLocalConversation, putLocalMessage, toast, useStore } from "@/state/store";
import { supports, type Feature } from "@/state/supports";
import { childrenIndex, leafOf, siblingsOf } from "@/state/tree";
import { ApprovalCard } from "./ApprovalCard";
import { Button, copyText, cx, duration, IconButton, menuContent, menuItem, Spinner, Tip, when } from "./common";
import { FileCard } from "./FileCard";
import { JobCard } from "./JobCard";
import { Thinking } from "./Thinking";
import { Markdown } from "./Markdown";
import { SourcesRow } from "./Sources";
import { sourcesOf } from "@/state/sources";
import { useTranscript } from "./appearance";
import { failureOf } from "./failure";
import { answerModel } from "./modelLabel";
import { isTemporary } from "@/state/temporary";
import { askSkillNames, useSkillNames } from "@/state/skills";
import { Activity, useDelegationRequest, usePinnedActivity } from "./LivePill";
import { ReadAloud } from "./ReadAloud";
import { commandReply } from "./commandReply";

type ToolPart = Extract<Part, { type: "tool_call" }>;

export const MessageView = memo(function MessageView({ id }: { id: string }) {
  const m = useStore((s) => s.conv?.messages[id]);
  if (!m) return null;
  return m.role === "user" ? <UserMessage m={m} /> : <AssistantMessage m={m} />;
});

function Siblings({ m }: { m: Message }) {
  const t = useT();
  const messages = useStore((s) => s.conv?.messages);
  if (!messages) return null;
  const { ids, index } = siblingsOf(messages, m);
  if (ids.length < 2) return null;
  const go = (to: string) => {
    const leaf = leafOf(messages, to);
    const convId = m.conversation_id;
    patchLocalConversation(convId, { current_message_id: leaf });
    api().patchConversation(convId, { current_message_id: leaf }).catch((e) => toast(errorText(e)));
  };
  return (
    <span className="inline-flex items-center text-[12px] text-faint">
      <IconButton label={t("Previous version")} disabled={index <= 0} onClick={() => go(ids[index - 1]!)}>
        <ChevronLeft size={14} />
      </IconButton>
      <span className="tabular-nums">
        {index + 1}/{ids.length}
      </span>
      <IconButton label={t("Next version")} disabled={index >= ids.length - 1} onClick={() => go(ids[index + 1]!)}>
        <ChevronRight size={14} />
      </IconButton>
    </span>
  );
}

function CopyButton({ text }: { text: string }) {
  const t = useT();
  const [done, setDone] = useState(false);
  return (
    <IconButton
      label={done ? t("Copied") : t("Copy")}
      onClick={async () => {
        if (await copyText(text)) {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        }
      }}
    >
      {done ? <Check size={14} /> : <Copy size={14} />}
    </IconButton>
  );
}

const textOf = (m: Message) => m.parts.filter((p) => p.type === "text").map((p) => (p as { text: string }).text).join("\n\n");

/**
 * What a question referred to (its `references`, 1.36.0), as today's question shows its «#» items beside its files: a
 * knowledge base, knowledge file or folder by its name, a web page by its name (its address in the tooltip), another
 * chat by its title, a project file by its name.
 */
function ReferenceChip({ r }: { r: Reference }) {
  const t = useT();
  const chatTitle = useStore((s) => ("conversation_id" in r ? s.app.conversations[r.conversation_id]?.title : undefined));
  const [icon, label, tip] =
    "path" in r
      ? [<FileCode2 size={12} />, r.path.split("/").pop() || r.path, r.path]
      : "conversation_id" in r
        ? [<MessagesSquare size={12} />, chatTitle || t("Chat"), t("Chat")]
        : r.kind === "collection"
          ? [<Database size={12} />, r.name, t("Collection")]
          : r.kind === "folder"
            ? [<Folder size={12} />, r.name, t("Folder")]
            : r.kind === "url"
              ? [<Globe size={12} />, r.name, r.id]
              : [<FileText size={12} />, r.name, r.kind === "file" ? t("File") : r.kind];
  return (
    <span data-testid="reference" title={tip} className="inline-flex max-w-60 items-center gap-1.5 rounded-md border border-line bg-raised px-2 py-1 text-[12px]">
      <span className="shrink-0 text-faint">{icon}</span>
      <span className="truncate">{label}</span>
    </span>
  );
}

/**
 * A «$» skill the question named, as 0.5's chat drew its <$id|name> mention: «$name», the id in the tooltip (B11).
 */
function SkillChip({ id }: { id: string }) {
  const name = useSkillNames((s) => s.names[id]);
  return (
    <span data-testid="skill" title={id} className="inline-flex max-w-60 items-center gap-1.5 rounded-md border border-line bg-raised px-2 py-1 text-[12px]">
      <Box size={12} className="shrink-0 text-faint" />
      <span className="truncate">{`$${name ?? id}`}</span>
    </span>
  );
}

function SkillChips({ ids }: { ids: string[] }) {
  useEffect(() => {
    if (ids.some((id) => !useSkillNames.getState().names[id])) askSkillNames();
  }, [ids]);
  return (
    <div className="mt-1 flex flex-wrap gap-1.5">
      {ids.map((id) => (
        <SkillChip key={id} id={id} />
      ))}
    </div>
  );
}

/** Only explicit messages from Arc. Keep this live region outside the collapsible job steps. */
const JobUpdates = memo(function JobUpdates({ jobId, after }: { jobId: string; after: string }) {
  const updates = useStore((s) => s.conv?.jobs[jobId]?.updates);
  const lang = useLang();
  const t = useT();
  return (
    <div aria-live="polite" aria-relevant="additions" className="min-w-0 self-stretch text-left">
      {updates?.map((update, i) => update.after_message_id === after && (
        <div key={i} className="mt-3">
          <div className="mb-1 flex flex-wrap items-baseline gap-x-2 text-[12px]">
            <span className="font-medium text-accent">Arc</span>
            <span className="text-muted">{t("Progress update")}</span>
            <span className="text-faint tabular-nums">{when(update.at, lang)}</span>
          </div>
          <p className="whitespace-pre-wrap wrap-anywhere" dir="auto">{update.text}</p>
        </div>
      ))}
    </div>
  );
});

function UserMessage({ m }: { m: Message }) {
  const t = useT();
  const lang = useLang();
  const avatar = useStore((s) => s.settings?.avatar);
  const correctionOf = useStore((s) => s.conv?.corrections[m.id]);
  const automatic = useStore((s) => isAutomaticResume(s.conv, m));
  const [editing, setEditing] = useState(false);
  if (automatic) {
    const title = t("Automatic resume");
    return (
      <div role="note" aria-label={title} className="py-(--message-y)" data-message-id={m.id}>
        <div className="flex items-start gap-2 rounded-xl border border-line bg-panel px-3 py-2 text-[13px]">
          <RotateCcw className="mt-0.5 shrink-0 text-accent" size={15} aria-hidden />
          <div>
            <div className="flex flex-wrap items-baseline gap-x-2">
              <span className="font-medium">{title}</span>
              <span className="text-[11.5px] text-muted">{when(m.created_at, lang)}</span>
              <Siblings m={m} />
            </div>
            <p>{t("After restarting, Earendel asked Arc to continue the interrupted project job.")}</p>
          </div>
        </div>
      </div>
    );
  }
  const text = textOf(m);
  return (
    <div className="group/msg flex flex-col items-end py-(--message-y)" data-message-id={m.id}>
      {editing ? (
        <EditBox m={m} initial={text} onDone={() => setEditing(false)} />
      ) : (
        <div className="flex max-w-[85%] items-start gap-2">
          <div className="min-w-0 rounded-2xl bg-panel px-3.5 py-2">
            {text && <div className="whitespace-pre-wrap break-words">{text}</div>}
            {m.attachments.length > 0 && (
              <div className="mt-1 flex flex-wrap gap-1.5">
                {m.attachments.map((a) => (
                  <FileCard key={a.attachment_id} id={a.attachment_id} given={a} compact />
                ))}
              </div>
            )}
            {(m.references?.length ?? 0) > 0 && (
              <div className="mt-1 flex flex-wrap gap-1.5">
                {m.references!.map((r, i) => (
                  <ReferenceChip key={i} r={r} />
                ))}
              </div>
            )}
            {skillsOf(m).length > 0 && <SkillChips ids={skillsOf(m)} />}
          </div>
          {avatar && <img src={avatar} alt="" className="mt-0.5 h-7 w-7 shrink-0 rounded-full object-cover" />}
        </div>
      )}
      {correctionOf && <div className="mt-1 text-[11.5px] text-faint">{t("Sent to the running project")}</div>}
      {!editing && (
        <div className="mt-0.5 flex items-center gap-0.5 opacity-0 transition-opacity group-hover/msg:opacity-100 focus-within:opacity-100">
          <span className="mr-1 text-[11.5px] text-faint">{when(m.created_at, lang)}</span>
          <Siblings m={m} />
          <CopyButton text={text} />
          <IconButton label={t("Edit")} onClick={() => setEditing(true)}>
            <Pencil size={14} />
          </IconButton>
        </div>
      )}
      {correctionOf && <JobUpdates jobId={correctionOf} after={m.id} />}
    </div>
  );
}

/** The Open WebUI skills a question named with «$» (`Message.skills`, 1.37.0; none before it). */
const skillsOf = (m: Message): string[] => m.skills ?? [];

function EditBox({ m, initial, onDone }: { m: Message; initial: string; onDone: () => void }) {
  const t = useT();
  const [text, setText] = useState(initial);
  const [busy, setBusy] = useState(false);
  const conv = useStore((s) => s.conv?.conversation);
  const submit = async () => {
    if (!text.trim()) return;
    setBusy(true);
    try {
      await api().edit(m.id, {
        client_message_id: newId(),
        text,
        attachments: m.attachments.map((a) => a.attachment_id),
        // An edit replaces the question's references (protocol 1.36.0): they are sent again, as today's edit
        // keeps the message's files; a host before 1.36.0 has none on the message.
        references: m.references ?? [],
        // Its «$» skills too (1.37.0), as today's edit keeps the <$id|label> tag in the text; empty when none.
        skills: skillsOf(m),
        model: chatTurnModel(conv?.model),
        reasoning: conv?.reasoning ?? null,
        client_id: CLIENT_ID,
      });
      onDone();
    } catch (e) {
      toast(errorText(e));
      setBusy(false);
    }
  };
  return (
    <div className="w-full max-w-[85%] rounded-2xl border border-accent/50 bg-raised p-2">
      <textarea
        autoFocus
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            void submit();
          }
          if (e.key === "Escape") onDone();
        }}
        rows={Math.min(12, Math.max(2, text.split("\n").length))}
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        className="w-full resize-none bg-transparent px-1.5 py-1 outline-none"
      />
      <div className="flex justify-end gap-2">
        <Button variant="quiet" onClick={onDone}>
          {t("Cancel")}
        </Button>
        <Button variant="primary" disabled={busy || !text.trim()} onClick={submit}>
          {t("Send")}
        </Button>
      </div>
    </div>
  );
}

// A virtualized transcript can keep an earlier, completed step in view
// while the active step or the actual permission controls are off screen.
function useVisibleDelegation(message: string, target?: string) {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!target || !root.current) return;
    const node = delegationTarget(root.current)?.watch;
    if (!node) return;
    const show = () => useProposalOpener.setState({ visibleMessage: message });
    const hide = () => {
      if (useProposalOpener.getState().visibleMessage === message) useProposalOpener.setState({ visibleMessage: null });
    };
    if (typeof IntersectionObserver === "undefined") {
      show();
      return hide;
    }
    let active = true;
    const threshold = 0.6;
    const observer = new IntersectionObserver(entries => {
      if (!active) return;
      const last = entries.at(-1);
      if (last?.isIntersecting && last.intersectionRatio >= threshold) show();
      else hide();
    }, { threshold });
    observer.observe(node);
    return () => { active = false; observer.disconnect(); hide(); };
  }, [message, target]);
  return root;
}

// Delegation has its own receipt. Keep the internal envelopes out of both
// the count and the tool details, even in the technical transcript.
const visibleTool = (p: ToolPart) => p.name !== "delegate_edit" && p.name !== "delegate_connector";

/** One disclosure per long reply. Reveal the original rows in place so
 * files, text and pending decisions never move out of sequence. As on a
 * project card the count is actions, excluding reasoning turns. */
function compactActivity(blocks: Block[], running: boolean, open: boolean): (Block | { kind: "history"; steps: number })[] {
  const folded = new Set<Block>();
  let steps = 0;
  for (const b of blocks) {
    if (b.kind === "thinking" && (!running || b.part.duration_ms != null)) folded.add(b);
    if (b.kind === "tools" && b.parts.every(p => visibleTool(p) && p.status === "ok")) {
      folded.add(b);
      steps += b.parts.length;
    }
  }
  if (!steps || folded.size < 3) return blocks;
  const first = blocks.findIndex(b => folded.has(b));
  const rows = open ? blocks : blocks.filter(b => !folded.has(b));
  return [...rows.slice(0, first), { kind: "history", steps }, ...rows.slice(first)];
}

function AssistantMessage({ m }: { m: Message }) {
  const t = useT();
  const lang = useLang();
  const [editing, setEditing] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const look = useTranscript();
  const pinned = usePinnedActivity(m);
  const command = commandReply(m);
  const delegate = delegationCall(m);
  const link = delegate && receipt(delegate);
  const feed = useProposalOpener(s => link && s.target?.id === m.conversation_id && s.feed?.conversation === m.conversation_id && s.feed.project === s.target.project ? s.feed : null);
  const flow = feed && link ? delegation(feed, link.id) : null;
  const activity = delegatedTools(m, flow);
  // Keep the pending decision by the composer when a long receipt grows.
  const decision = useDelegationRequest(m);
  const permission = decision?.reason === "delegate_connector" ? decision.id : null;
  const tools = { ...activity, waiting: !!permission };
  const connector = activity.calls.findLast(c => c.status === "running");
  const target = decision ? "approval-" + decision.id : connector ? "connector-" + connector.id
    : flow?.active ? "step-" + flow.active.id : flow?.pending ? "pending-" + flow.latest.id : undefined;
  const root = useVisibleDelegation(m.id, pinned ? target : undefined);
  const blocks = groupParts(m.parts);
  const running = m.status === "running" || m.status === "queued";
  const rows = look.reasoningOpen || look.stepsOpen ? blocks : compactActivity(blocks, running, historyOpen);
  const lastText = [...blocks].reverse().find((b) => b.kind === "text");
  const sources = sourcesOf(m);
  if (editing) {
    return (
      <div className="py-(--message-y)" data-message-id={m.id}>
        <AnswerEditBox m={m} onDone={() => setEditing(false)} />
      </div>
    );
  }
  return (
    <div ref={root} className="group/msg py-(--message-y)" data-message-id={m.id}>
      {rows.map((b) => {
        switch (b.kind) {
          case "history":
            return (
              <button key="history" type="button" aria-expanded={historyOpen} onClick={() => setHistoryOpen(!historyOpen)}
                className="focus-ring my-1 flex min-h-7 max-w-full items-center gap-1.5 rounded-control px-1 text-left text-[12.5px] text-muted hover:bg-panel hover:text-ink">
                <ListChecks size={14} className="shrink-0" aria-hidden />
                <span>{t("What Arc did")} · {plural(lang, b.steps, "1 step", "{n} steps")}</span>
                <ChevronRight size={13} className={cx("shrink-0 transition-transform motion-reduce:transition-none", historyOpen && "rotate-90")} aria-hidden />
              </button>
            );
          case "thinking": {
            const live = running && b.part.duration_ms == null;
            return <Thinking key={`${b.index}:${look.reasoningOpen}`} text={b.part.text} ms={b.part.duration_ms ?? null} live={live} open={look.reasoningOpen} />;
          }
          case "tools": {
            const parts = b.parts.filter(visibleTool);
            return parts.length ? <ToolGroup key={`${b.index}:${look.stepsOpen}`} parts={parts} evidence={command?.evidence} open={look.stepsOpen} technical={look.technical} detail={look.toolDetail} /> : null;
          }
          case "text":
            // The runner's fixed progress sentence belongs to the original
            // delivery. Once a live receipt exists, it supersedes that sentence.
            if (flow && delegate?.call_id === "delegate-" + flow.original.id) return null;
            return (
              <div key={b.index} className="my-1">
                {command?.literal ? (
                  <div className="prose-arc font-mono whitespace-pre-wrap break-words">{command.text}</div>
                ) : (
                  <Markdown text={command?.text ?? b.text} streaming={running && b === lastText} sources={sources} />
                )}
              </div>
            );
          case "file":
            return (
              <div key={b.index}>
                <FileCard message={m.id} id={b.attachment_id} provisional={running} />
              </div>
            );
          case "job":
            return (
              <Fragment key={b.index}>
                <JobCard pinned={pinned} answerRunning={running} answerError={m.status === "failed" ? m.error : undefined} jobId={b.job_id} approvals={b.approvals} files={b.files} />
                <JobUpdates jobId={b.job_id} after={m.id} />
              </Fragment>
            );
          case "approval":
            return b.approval_id === permission ? null : <ApprovalCard key={b.index} id={b.approval_id} />;
          case "notice":
            return (
              <p key={b.index} className={cx("my-1 flex items-start gap-1.5 text-[12.5px]", b.level === "error" ? "text-bad" : b.level === "warning" ? "text-warn" : "text-muted")}>
                <Info size={13} className="mt-0.5 shrink-0" />
                {b.text}
              </p>
            );
        }
      })}
      {flow ? <DelegationCard flow={flow} tools={tools} /> : <>
        <ConnectorActivity tools={tools} />
        {link && <ProposalLink {...link} conversation={m.conversation_id} />}
      </>}
      {permission && <ApprovalCard id={permission} />}
      <SourcesRow sources={sources} messageId={m.id} />
      {m.status === "queued" && <div role="status" className="my-1.5 flex items-center text-[13px] leading-5 text-muted">
        <Tip text={t("Arc will read this message after the previous answer.")}>
          <span tabIndex={0} className="focus-ring inline-flex cursor-help items-center gap-1.5 rounded-control py-0.5 font-medium">
            <Clock3 size={14} aria-hidden />{t("Queued")}
          </span>
        </Tip>
        <span className="sr-only">{t("Arc will read this message after the previous answer.")}</span>
      </div>}
      {m.status === "running" && !pinned && !flow && <Activity m={m} />}
      {!running && <Ending m={m} />}
      {!running && (
        <div className="mt-1 flex items-center gap-0.5 opacity-0 transition-opacity group-hover/msg:opacity-100 focus-within:opacity-100">
          <Siblings m={m} />
          <CopyButton text={command?.text ?? textOf(m)} />
          <ReadAloud text={command?.text ?? textOf(m)} />
          <RegenerateMenu m={m} />
          <RateAnswer m={m} />
          <MoreActions m={m} onEdit={() => setEditing(true)} />
          <Usage m={m} />
          {m.model && <AnswerModel id={m.model} reasoning={m.reasoning ?? null} />}
        </div>
      )}
      <span className="sr-only" aria-live="polite">
        {m.status === "complete" ? t("Answer complete") : ""}
      </span>
    </div>
  );
}

/** A new answer to the same message, with the chat's current model and reasoning. */
function regenerate(m: Message) {
  const conv = useStore.getState().conv?.conversation;
  api()
    .regenerate(m.id, { client_message_id: newId(), model: chatTurnModel(conv?.model), reasoning: conv?.reasoning ?? null, client_id: CLIENT_ID })
    .catch((e) => toast(errorText(e)));
}

/** Regenerate: again with the chat's model, or with another model on this Mac (inventory 3.6). */
function RegenerateMenu({ m }: { m: Message }) {
  const t = useT();
  const models = useStore((s) => s.models?.models);
  const others = (models ?? []).filter((x) => x.available && x.id !== m.model);
  const again = (model?: string) => {
    const conv = useStore.getState().conv?.conversation;
    api()
      .regenerate(m.id, { client_message_id: newId(), model: model ?? chatTurnModel(conv?.model), reasoning: model ? null : (conv?.reasoning ?? null), client_id: CLIENT_ID })
      .catch((e) => toast(errorText(e)));
  };
  return (
    <DropdownMenu.Root>
      <Tip text={t("Regenerate")}>
        <DropdownMenu.Trigger asChild>
          <button type="button" aria-label={t("Regenerate")} className="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted hover:bg-panel hover:text-ink">
            <RotateCcw size={14} />
          </button>
        </DropdownMenu.Trigger>
      </Tip>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} className={menuContent}>
          <DropdownMenu.Item className={menuItem} onSelect={() => again()}>
            <RotateCcw size={14} />
            {t("Try again")}
          </DropdownMenu.Item>
          {others.length > 0 && (
            <>
              <DropdownMenu.Separator className="my-1 h-px bg-line" />
              <DropdownMenu.Label className="px-2 pt-1 pb-0.5 text-[11px] font-semibold tracking-wide text-faint uppercase">{t("Try again with")}</DropdownMenu.Label>
              {others.map((x) => (
                <DropdownMenu.Item key={x.id} className={menuItem} onSelect={() => again(x.id)}>
                  <span className="truncate">{x.name}</span>
                </DropdownMenu.Item>
              ))}
            </>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/** A control whose route the host does not have yet: drawn in its place, says why, does nothing. */
function NeedsHost({ feature, label, children }: { feature: Feature; label: string; children: React.ReactNode }) {
  const t = useT();
  const protocol = useStore((s) => s.system?.protocol);
  if (supports(protocol, feature)) return null; // the working control replaces this once the route exists
  return (
    <Tip text={t("{action}: needs a newer Earendel host", { action: label })}>
      <button type="button" aria-label={label} aria-disabled="true" className="inline-flex h-7 w-7 cursor-default items-center justify-center rounded-md text-faint/60">
        {children}
      </button>
    </Tip>
  );
}

/**
 * The answer's other actions (1.14.0): put it in your own words (a new version), let Arc go on where it
 * ended, start a new chat from here. An older host shows them greyed with the reason.
 */
function MoreActions({ m, onEdit }: { m: Message; onEdit: () => void }) {
  const t = useT();
  const protocol = useStore((s) => s.system?.protocol);
  const messages = useStore((s) => s.conv?.messages);
  const conv = useStore((s) => s.conv?.conversation);
  const canContinue = m.status !== "empty" && textOf(m).trim() !== "" && !childrenIndex(messages ?? {}).has(m.id);
  const items: { f: Feature; label: string; icon: React.ReactNode; run: () => void; hidden?: boolean }[] = [
    { f: "edit_answer", label: t("Edit the answer"), icon: <Pencil size={14} />, run: onEdit },
    {
      f: "continue",
      label: t("Continue the answer"),
      icon: <StepForward size={14} />,
      hidden: !canContinue,
      run: () =>
        void api()
          .continueAnswer(m.id, { model: chatTurnModel(conv?.model), reasoning: conv?.reasoning ?? null, client_id: CLIENT_ID })
          .catch((e) => toast(errorText(e))),
    },
    {
      f: "fork",
      label: t("Fork the chat from here"),
      icon: <GitBranch size={14} />,
      // A temporary chat is not forked: it would be saved (the host answers 400, protocol §4.7).
      hidden: isTemporary(conv),
      run: () =>
        void api()
          .fork(m.conversation_id, { message_id: m.id, id: newId() })
          .then((c) => navigate(c.id), (e) => toast(errorText(e))),
    },
  ];
  const shown = items.filter((i) => !i.hidden);
  return (
    <DropdownMenu.Root>
      <Tip text={t("More")}>
        <DropdownMenu.Trigger asChild>
          <button type="button" aria-label={t("More")} className="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted hover:bg-panel hover:text-ink">
            <MoreHorizontal size={14} />
          </button>
        </DropdownMenu.Trigger>
      </Tip>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} className={menuContent}>
          {shown.map((i) => (
            <DropdownMenu.Item key={i.f} className={menuItem} disabled={!supports(protocol, i.f)} onSelect={i.run}>
              {i.icon}
              <span className="flex-1">{i.label}</span>
            </DropdownMenu.Item>
          ))}
          {shown.some((i) => !supports(protocol, i.f)) && <p className="max-w-56 px-2 pt-1 pb-1.5 text-[11.5px] text-faint">{t("The greyed actions need a newer Earendel host.")}</p>}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/**
 * Good / Bad response (inventory 3.12, 1.14.0): pressing the chosen one again takes it away. After a
 * rating a small box asks what was good or bad; the note is optional and goes with the rating.
 */
function RateAnswer({ m }: { m: Message }) {
  const t = useT();
  const protocol = useStore((s) => s.system?.protocol);
  const [asking, setAsking] = useState<RatingValue | null>(null);
  const [note, setNote] = useState("");
  if (!supports(protocol, "feedback")) {
    return (
      <>
        <NeedsHost feature="feedback" label={t("Good response")}>
          <ThumbsUp size={14} />
        </NeedsHost>
        <NeedsHost feature="feedback" label={t("Bad response")}>
          <ThumbsDown size={14} />
        </NeedsHost>
      </>
    );
  }
  const current = m.feedback?.rating ?? null;
  const send = (rating: RatingValue | null, withNote?: string) =>
    api()
      .rate(m.id, { rating, note: withNote?.trim() || null })
      .then(putLocalMessage, (e) => toast(errorText(e)));
  const press = (r: RatingValue) => {
    if (current === r) {
      setAsking(null);
      return void send(null);
    }
    setNote("");
    setAsking(r);
    void send(r);
  };
  const thumb = (r: RatingValue) => {
    const on = current === r;
    const Icon = r === "good" ? ThumbsUp : ThumbsDown;
    return (
      <IconButton label={r === "good" ? t("Good response") : t("Bad response")} aria-pressed={on} onClick={() => press(r)}>
        <Icon size={14} className={on ? "text-accent" : undefined} fill={on ? "currentColor" : "none"} fillOpacity={0.18} />
      </IconButton>
    );
  };
  return (
    <Popover.Root open={asking != null} onOpenChange={(o) => !o && setAsking(null)}>
      <Popover.Anchor asChild>
        <span className="inline-flex items-center gap-0.5">
          {thumb("good")}
          {thumb("bad")}
        </span>
      </Popover.Anchor>
      <Popover.Portal>
        <Popover.Content side="bottom" align="start" sideOffset={6} className="z-50 w-80 animate-pop-in rounded-menu border border-line bg-raised p-3 text-[13px] shadow-pop">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (asking) void send(asking, note);
              setAsking(null);
            }}
          >
            <label className="mb-1.5 block text-[12.5px] text-muted" htmlFor={`note-${m.id}`}>
              {asking === "good" ? t("What was good? (optional)") : t("What went wrong? (optional)")}
            </label>
            <input
              id={`note-${m.id}`}
              autoFocus
              value={note}
              maxLength={1000}
              onChange={(e) => setNote(e.target.value)}
              className="focus-ring h-8 w-full rounded-control border border-edge bg-bg px-2 outline-none"
            />
            <div className="mt-2 flex justify-end gap-2">
              <Button type="button" variant="quiet" size="sm" onClick={() => setAsking(null)}>
                {t("Skip")}
              </Button>
              <Button type="submit" variant="primary" size="sm" disabled={!note.trim()}>
                {t("Save the note")}
              </Button>
            </div>
          </form>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** The answer in the person's own words: a new version beside Arc's, shown at once; no turn runs. */
function AnswerEditBox({ m, onDone }: { m: Message; onDone: () => void }) {
  const t = useT();
  const [text, setText] = useState(textOf(m));
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    try {
      await api().editAnswer(m.id, { client_message_id: newId(), text });
      onDone();
    } catch (e) {
      toast(errorText(e));
      setBusy(false);
    }
  };
  return (
    <div className="rounded-2xl border border-accent/50 bg-raised p-2">
      <textarea
        autoFocus
        aria-label={t("Edit the answer")}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing) {
            e.preventDefault();
            void submit();
          }
          if (e.key === "Escape") onDone();
        }}
        rows={Math.min(20, Math.max(4, text.split("\n").length + 1))}
        className="w-full resize-y bg-transparent px-1.5 py-1 outline-none"
      />
      <div className="flex items-center justify-end gap-2">
        <span className="mr-auto pl-1.5 text-[11.5px] text-faint">{t("Saved as a new version; Arc's stays.")}</span>
        <Button variant="quiet" onClick={onDone}>
          {t("Cancel")}
        </Button>
        <Button variant="primary" disabled={busy || !text.trim()} onClick={submit}>
          {t("Save")}
        </Button>
      </div>
    </div>
  );
}

function Usage({ m }: { m: Message }) {
  const t = useT();
  const u = m.usage;
  if (!u) return null;
  const rows = [
    u.prompt_tokens != null && t("{n} tokens read", { n: u.prompt_tokens }),
    u.cached_tokens != null && t("{n} tokens reused", { n: u.cached_tokens }),
    u.first_token_ms != null && t("First token in {ms} ms", { ms: u.first_token_ms }),
    u.completion_tokens != null && t("{n} tokens written", { n: u.completion_tokens }),
    u.tokens_per_second != null && t("{n} tokens/s", { n: u.tokens_per_second.toFixed(1) }),
    u.duration_ms != null && t("took {time}", { time: duration(u.duration_ms) }),
  ].filter(Boolean);
  if (!rows.length) return null;
  return (
    <Tip text={<div className="space-y-0.5">{rows.map((r, i) => <div key={i}>{r}</div>)}</div>}>
      <button type="button" aria-label={t("Usage")} className="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted hover:bg-panel hover:text-ink">
        <Info size={14} />
      </button>
    </Tip>
  );
}

function Ending({ m }: { m: Message }) {
  const t = useT();
  if (m.status === "stopped") return <p className="my-1 text-[12.5px] text-faint">{t("Stopped")}</p>;
  if (m.status === "failed") return <Failed m={m} />;
  if (m.status === "empty")
    return (
      <p className="my-1 text-[12.5px] text-warn">
        {t("Arc finished without writing an answer.")} {m.error}
      </p>
    );
  return null;
}

/** A failed answer: why, in a sentence (failure.ts); the host's code only under «Details», closed. */
function Failed({ m }: { m: Message }) {
  const t = useT();
  const engineDown = useStore((s) => s.system?.ready?.engine === false || !!s.system?.reasons?.includes("engine_unreachable"));
  const { text, code } = failureOf(m.error, engineDown);
  return (
    <div className="my-1 text-[12.5px]">
      <p className="flex items-start gap-2 text-bad">
        <AlertTriangle size={13} className="mt-[3px] shrink-0" />
        <span>{t(text)}</span>
      </p>
      <Button variant="quiet" size="xs" className="mt-1 ml-3" onClick={() => regenerate(m)}>
        <RotateCcw size={12} />
        {t("Try again")}
      </Button>
      {code && (
        <details className="mt-0.5 ml-5 text-faint">
          <summary className="w-fit cursor-default select-none hover:text-muted">{t("Details")}</summary>
          <code className="mt-0.5 block font-mono text-[11.5px] break-all select-text">{code}</code>
        </details>
      )}
    </div>
  );
}

// A restart can leave a started tool with no final output. In either case
// the live project panel looks up the assignment again, never trust chat text.
function ProposalLink({ id, delivered, conversation }: { id: string; delivered: boolean; conversation: string }) {
  const t = useT();
  const target = useProposalOpener(s => s.target);
  if (!target || target.id !== conversation) return null;
  return <div className="my-2">
    <Button size="sm" onClick={() => target.show(id)}>
      <FileCode2 size={15} aria-hidden />{delivered ? t("Review proposal") : t("Open delegation")}
    </Button>
  </div>;
}

/** `technical`: tools named as they are; `detail`: the data each got and gave (Settings › Appearance › Chat). */
function ToolGroup({ parts, open: first, technical, detail, evidence }: { parts: ToolPart[]; open: boolean; technical: boolean; detail: boolean; evidence?: string }) {
  const t = useT();
  const [open, setOpen] = useState(first);
  const failed = parts.find((p) => p.status === "error");
  // While a step runs, what it does now; then what Arc did, in words per kind (3.16, as 0.5): the tool's own name
  // only in the opened list, in the Technical view.
  const now = parts.find((p) => p.status === "running");
  const label = now ? t(toolLabel(now.name)) : failed ? null : toolsDone(parts.map((p) => p.name)).map(([key, n]) => t(key, { n })).join(" · ");
  return (
    <div className="my-1 text-[12.5px]">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="focus-ring flex max-w-full min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left text-muted hover:bg-panel">
        {now ? <Spinner className="text-accent" /> : failed ? <AlertTriangle size={13} className="shrink-0 text-bad" aria-hidden /> : <Wrench size={13} className="shrink-0 text-faint" aria-hidden />}
        {label && <span>{label}</span>}
        {failed && <span className="text-bad">{t("Error")} · {t(toolLabel(failed.name))}</span>}
        <ChevronRight size={13} aria-hidden className={cx("shrink-0 transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <ul className="mt-0.5 ml-5 space-y-1.5">
          {parts.map((p) => (
            <li key={p.call_id}>
              <div className="flex items-center gap-1.5">
                {p.status === "running" ? <Spinner /> : p.status === "ok" ? <Check size={12} className="text-ok" /> : <X size={12} className="text-bad" />}
                <span className={technical ? "font-mono text-[12px]" : ""}>{technical ? p.name : t(toolLabel(p.name))}</span>
                {p.finished_at && <span className="text-[11.5px] text-faint">{duration(p.finished_at - p.started_at)}</span>}
              </div>
              {detail && (
                <>
                  <pre className="mt-0.5 max-h-40 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre-wrap">{JSON.stringify(p.arguments, null, 2)}</pre>
                  {p.output && <pre className="mt-0.5 max-h-60 overflow-auto rounded border border-line bg-panel px-2 py-1 font-mono text-[11.5px] whitespace-pre-wrap">{evidence ?? p.output}</pre>}
                </>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** The model an answer came from, and the reasoning it ran with (1.52.0): «Automatic · High» when the host chose. */
function AnswerModel({ id, reasoning }: { id: string; reasoning: ReasoningUsed | null }) {
  const t = useT();
  const lang = useLang();
  const name = useStore((s) => answerModel(id, s.models?.models));
  const level = reasoning ? levelName(lang, { id: reasoning.used, name: reasoning.used }) : null;
  const shown = level && (reasoning!.chosen == null ? t("Auto · {name}", { name: level }) : level);
  return (
    <span className="ml-1 text-[11.5px] text-faint">
      {name}
      {shown && <span title={t("Reasoning")}> · {shown}</span>}
    </span>
  );
}

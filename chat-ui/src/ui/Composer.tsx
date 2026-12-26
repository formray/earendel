import { displayModel } from "@/modelSlots";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type SetStateAction } from "react";
import { createStore, useStore as useQueue, type StoreApi } from "zustand";
import { DropdownMenu } from "radix-ui";
import { ArrowUp, BookMarked, BookUser, SendHorizontal, Wrench, Box, Check, ChevronDown, ChevronRight, Cloud, Database, Download, Eye, FileCode2, FileText, FileUp, Folder, Globe, Laptop, Link2, Link2Off, Loader2, MessagesSquare, Paperclip, Plus, Square, X } from "lucide-react";
import type { Attachment, Conversation, ModelChoice, ToolEntry } from "@/contract";
import { ApiError, newId } from "@/api/client";
import { LEVEL_HINT, levelName, useLang, useT } from "@/i18n/i18n";
import { isRunning } from "@/state/app";
import { choose, useDraftChoice, type Choice } from "@/state/choice";
import { chatProject, newChatIn, refreshProjects, useHostProjects } from "@/state/projects";
import { CheckDraft } from "@/state/checkDraft";
import { chipsOf, draftKey, draftOf, NO_SELECTION, saveChips, saveDraft, webChoice, type DraftRef, type DraftSkill, type Selection } from "@/state/drafts";
import { rememberSkillNames } from "@/state/skills";
import { OPEN_EXAMPLES, TryArc } from "./TryArc";
import { onModelChange } from "@/state/selection";
import { atQuery, replaceAt, throttle, type AtQuery } from "@/state/mention";
import { fillTags, promptFields, replaceTrigger, replaceVariables, triggerQuery, type PromptItem, type Trigger } from "@/state/commands";
import type { VariableField } from "@/state/chatVariables";
import type { Profile } from "@/settings/Profile";
import { runCommand } from "@/frame/shell";
import { LivePill } from "./LivePill";
import { CommandMenu, type CommandPick } from "./CommandMenu";
import { StatusPanel } from "./StatusPanel";
import { navigate, useRoute, watchSelection } from "@/state/route";
import { visibleBranch } from "@/state/tree";
import { submit } from "@/state/submit";
import { useDraftAppender, useIdleComposer, useProposalOpener } from "@/state/idleComposer";
import { sentReasoning, turnModel, type TurnModel } from "@/state/turnModel";
import { windowId } from "@/state/windowId";
import { api, CLIENT_ID, errorText, refreshModels, rememberAttachment, toast, useStore } from "@/state/store";
import { Button, cx, Dialog, lockedWidth, menuContent, menuItem, MenuItem, Tip } from "@/kit";
import { bytes } from "./common";
import { CallButton, CallPanel } from "./CallPanel";
import { ChatVariablesButton, ChatVariablesDialog } from "./ChatVariables";
import { formOf, saveVariables, useChatVariableFields, useDraftVariables, valuesFor } from "@/state/chatVariables";
import { Dictate } from "./Dictate";
import { insertDictated } from "@/voice/dictation";
import { useCall } from "@/voice/session";
import { memoryOf, setMemory, useDraftMemory } from "@/state/personalMemory";
import { supports } from "@/state/supports";
import { loadTools, sentIds, toggled, toolsOn, useTools } from "@/state/tools";
import { isValidHttpUrl } from "@/state/knowledge";
import { COMPOSER_FOCUS_EVENT, focusAtEnd } from "./composerFocus";
import { ensureTemporaryId, FLUSH_DRAFT_EVENT, isTemporary, movePendingDraft, setTemporary, useTemporary } from "@/state/temporary";
import { modelName, modelParts, modelShort, nearestLevel, type NamedModel } from "./modelLabel";
import { ProjectMenu } from "./ProjectMenu";
import { Assignments, ProjectNotes, type ProjectAction } from "./ProjectActions";
import { CodingRow } from "@/workspace/git/CodingRow";
import { folderKey, refreshStatus } from "@/workspace/git/store";
import { chatId } from "@/state/lanes";
import { parseChatDefaults, parseJobDefaults } from "@/settings/jobDefault";
import { useHostRead } from "@/settings/host";
import { useChatWidth, useComposerStyle } from "./appearance";

type Pending = { key: string; name: string; size: number; status: "uploading" | "ready" | "failed"; id?: string; error?: string; media?: string };
const toggleCircle = "inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full border";
const activeCircle = cx(toggleCircle, "border-accent/25 bg-accent-soft text-accent hover:brightness-95");

const readyFiles = (files: Pending[]) => files.flatMap((f) =>
  f.status === "ready" && f.id ? [{ id: f.id, name: f.name, size: f.size }] : [],
);

const localDraftModel = (m?: ModelChoice) =>
  m?.available && m.slot && !m.cloud && !m.base && !m.id.startsWith("cloud/") ? m : null;

// A file can finish while its composer is unmounted. Keep just the in-flight queue available
// to the same draft on return, and persist the host's ids when the last upload finishes.
const uploadingDrafts = new Map<string | null, { queue: StoreApi<Pending[]>; temporary: boolean }>();

// Turning temporary mode off ends all its pending chats, including a project currently hidden.
// A late upload response must not put one of their file ids back into a regular draft.
useTemporary.subscribe((now, before) => {
  if (!before.on || now.on) return;
  for (const [key, draft] of uploadingDrafts) {
    if (!draft.temporary) continue;
    uploadingDrafts.delete(key);
    draft.queue.setState([], true);
  }
});

function useDraftFiles(key: string | null, temporary: boolean) {
  const [queue] = useState(() => uploadingDrafts.get(key)?.queue ?? createStore<Pending[]>(() =>
    chipsOf(key).files.map((f) => ({ key: f.id, ...f, status: "ready" })),
  ));
  const files = useQueue(queue);
  const setFiles = useCallback((next: SetStateAction<Pending[]>) => {
    queue.setState(next, true);
    const current = queue.getState();
    if (current.some((f) => f.status === "uploading")) uploadingDrafts.set(key, { queue, temporary });
    else if (uploadingDrafts.get(key)?.queue === queue) {
      uploadingDrafts.delete(key);
      saveChips(key, { ...chipsOf(key), files: readyFiles(current) });
    }
  }, [key, queue, temporary]);
  return [files, setFiles] as const;
}

/** Context for the message: another chat, a file of the chat's project picked with `@`, or knowledge picked with «#». */
type Ref = DraftRef;
const refKey = (r: Ref) => ("path" in r ? "f:" + r.path : "kind" in r ? `k:${r.kind}:${r.id}` : "c:" + r.conversation_id);
/** What a send names: the chip's title stays in the page. «#» knowledge as the import names it, `{kind, id, name}`. */
const sentRef = (r: Ref) => ("path" in r ? { path: r.path } : "kind" in r ? { kind: r.kind, id: r.id, name: r.name } : { conversation_id: r.conversation_id });
const refIcon = (r: Ref) => ("path" in r ? <FileCode2 size={12} /> : "kind" in r ? (r.kind === "collection" ? <Database size={12} /> : r.kind === "folder" ? <Folder size={12} /> : <FileText size={12} />) : <MessagesSquare size={12} />);

/**
 * The typing ping, at most once a second and never in the way of typing: the engine's own check gives it
 * back (chat-protocol §4.2), and a running Earendel check stops for the person's work (today's window
 * posts the same, `EarendelWindow.swift`; an older host refuses it, which changes nothing).
 */
const ping = throttle(() => {
  void api().activity().catch(() => undefined);
  void api().host().request("POST", "/verification/activity", undefined, { "X-Earendel-Window": windowId() }).catch(() => undefined);
}, 1000);

/** The files a person dropped anywhere on the conversation reach the composer through this event. */
export const FILES_EVENT = "earendel:files";
/** A prompt picked outside the composer (a new chat's «Suggested») replaces its text, ready to edit or send. */
export const COMPOSE_EVENT = "earendel:compose";

export function Composer({ conversation }: { conversation: Conversation | null }) {
  // All unsent chats have the same route. Own the input state by project, not by that shared URL.
  const key = useDraftChoice((s) => draftKey(conversation?.id ?? null, s.project));
  return <DraftComposer key={key ?? ""} conversation={conversation} storage={key} />;
}

function DraftComposer({ conversation, storage }: { conversation: Conversation | null; storage: string | null }) {
  const t = useT();
  const id = conversation?.id ?? null;
  const settings = useStore((s) => s.settings);
  const models = useStore((s) => s.models);
  const width = useChatWidth();
  const style = useComposerStyle();
  const running = useStore((s) => (id ? isRunning(s.app, id) || Object.values(s.conv?.messages ?? {}).some((m) => m.status === "running" || m.status === "queued") : false));
  const [text, setText] = useState(() => draftOf(storage));
  const [checkDraft, setCheckDraft] = useState<CheckDraft | null>(null);
  // A draft keeps its uploaded files and references with its text, so leaving the chat loses nothing.
  const [refs, setRefs] = useState<Ref[]>(() => chipsOf(storage).refs);
  // The skills named with «$» (1.37.0): today's composer keeps them in the tab's draft, not in the chat.
  const [skills, setSkills] = useState<DraftSkill[]>(() => chipsOf(storage).skills ?? []);
  const hasSkills = useStore((s) => supports(s.system?.protocol, "skills"));
  // «#» knowledge (1.40.0: GET /knowledge, the `{kind, id, name}` reference the import also makes).
  const hasKnowledge = useStore((s) => supports(s.system?.protocol, "knowledge"));
  const hasFolders = useStore((s) => supports(s.system?.protocol, "knowledge_folders"));
  // Web search, from the chat's draft when it has one, else the person's default (today's webSearchEnabled).
  const webDefault = settings?.web_search_default ?? true;
  const [{ web, webManual }, setWeb] = useState(() => webChoice(chipsOf(storage), webDefault));
  const savedWeb = webManual || web !== webDefault ? { web, webManual } : {};
  // Arc's tools for the next send (1.53.0): null while the person keeps the defaults.
  const hasTools = useStore((s) => supports(s.system?.protocol, "tools_menu"));
  const tools = useTools((s) => s.tools);
  const [toolIds, setToolIds] = useState<string[] | null>(null);
  const [connectorsOff, setConnectorsOff] = useState(false);
  useEffect(() => {
    if (hasTools) loadTools();
  }, [hasTools]);
  const draftConv = useDraftChoice();
  const [sending, setSending] = useState(false);
  // Personal memory for this chat (today's «+» row and its chip), where the host keeps it (1.28.0).
  const hasMemory = useStore((s) => supports(s.system?.protocol, "personal_memory"));
  const memory = memoryOf(conversation, useDraftMemory((s) => s.on));
  // A voice call in this chat (or in the new chat it was opened from) takes the composer's place.
  const inCall = useCall((s) => !!s.call && s.conversationId === id);
  // The turn a Stop was asked for: the button spins only while that same turn still runs.
  const runningKey = useStore((s) => {
    if (!id) return null;
    const m = Object.values(s.conv?.messages ?? {}).find((x) => x.status === "running" || x.status === "queued");
    return m ? m.id : isRunning(s.app, id) ? "job" : null;
  });
  const [stopFor, setStopFor] = useState<string | null>(null);
  const stopping = running && stopFor != null && stopFor === runningKey;
  const area = useRef<HTMLTextAreaElement>(null);
  const [at, setAt] = useState<AtQuery | null>(null);
  const pickerKeys = useRef<((e: React.KeyboardEvent) => boolean) | null>(null);
  // Today's «/» list (MessageInput.svelte 1427): the word the caret is in, and the list's keys while it shows.
  const [trig, setTrig] = useState<Trigger | null>(null);
  const commandKeys = useRef<((e: React.KeyboardEvent) => boolean) | null>(null);
  const [modelOpen, setModelOpen] = useState(false);
  const [examplesOpen, setExamplesOpen] = useState(false);
  // Fork and Status need a chat with messages (today's history.currentId); Fork also a host that forks.
  const hasMessages = useStore((s) => !!id && s.conv?.conversation.id === id && Object.keys(s.conv.messages).length > 0);
  // A temporary chat is not forked (it would be saved: the host answers 400, protocol §4.7).
  const canFork = useStore((s) => hasMessages && !isTemporary(conversation) && supports(s.system?.protocol, "fork"));
  // Today's temporary switch (1.39.0): on a new chat only; the box is dashed while it is on and in a temporary chat.
  const canTemporary = useStore((s) => !id && supports(s.system?.protocol, "temporary"));
  const temporaryOn = useTemporary((s) => s.on);
  const temporary = id ? isTemporary(conversation) : canTemporary && temporaryOn;
  const [files, setFiles] = useDraftFiles(storage, !id && temporary);
  // Files attached before the switch changed belong to the other kind of chat (a temporary chat's send finds only
  // its own files), so they leave the new chat's box.
  const wasTemporary = useRef(temporaryOn);
  useEffect(() => {
    if (wasTemporary.current !== temporaryOn && !id) setFiles([]);
    wasTemporary.current = temporaryOn;
  }, [temporaryOn, id, setFiles]);
  // The chat whose Status panel is open: another chat's composer does not show it.
  const [statusFor, setStatusFor] = useState<string | null>(null);
  // A picked Prompt's own {{variables}}, waiting for today's Input Variables form.
  const [promptForm, setPromptForm] = useState<VariableField[] | null>(null);
  const lang = useLang();

  const model = conversation ? (conversation.model ?? null) : draftConv.model;
  // Today's tools, skills and filters selections: from the chat's draft when it has them, else the model's
  // defaults (Chat.svelte restoreChatInput, else setDefaults); a model change sets the new model's defaults.
  // A selection made (by a model change, or kept in the draft) stays; with none, the turn and the «+» rows (to
  // come with host-workspace's request fields) take the model's defaults, `onModelChange(models, model).selection`.
  const [chosen, setChosen] = useState<Selection | null>(() => chipsOf(storage).selection ?? null);
  const reasoning = conversation ? (conversation.reasoning ?? null) : draftConv.reasoning;
  const use = turnModel(models, model);
  // A chat's project is the one it names (the sidebar's `chatProject`).
  const project = conversation ? chatProject(conversation) : draftConv.project;
  const [panel, setPanel] = useState<ProjectAction | null>(null);
  const route = useRoute();
  const scope = id && route === id && project && !temporary && !conversation?.archived ? { conversation: id, project } : null;
  if (panel && panel.project !== scope?.project) setPanel(null);
  const activeProject = scope?.project;
  useEffect(() => {
    if (!activeProject || !id || inCall) return;
    const target = { id, project: activeProject, show: (assignment: string) => setPanel({ kind: "delegate", project: activeProject, assignment }) };
    useProposalOpener.setState({ target });
    return () => {
      if (useProposalOpener.getState().target === target) useProposalOpener.setState({ target: null, feed: null });
    };
  }, [activeProject, id, inCall]);
  const selected = models?.models.find((m) => m.id === (model ?? models.default));
  // The host lists installed models before the composer mounts. Restore once per draft, without
  // running the picker's Web defaults or writing this choice into the window's last-model setting.
  const [restored] = useState(() => {
    if (id || temporaryOn || !text.trim()) return null;
    const saved = chipsOf(storage).localModel;
    if (!saved) return null;
    const local = localDraftModel(models?.models.find((m) => m.id === saved.id));
    if (!local || local.name !== saved.name || (local.quant ?? null) !== saved.quant) return null;
    return { model: local.id, reasoning: local.reasoning.find((l) => l.id === saved.reasoning)?.id ?? null };
  });
  useLayoutEffect(() => {
    if (!restored) return;
    const before = useDraftChoice.getState();
    useDraftChoice.setState(restored);
    return () => {
      // Leaving for another project can keep the same new-chat URL. Leave its default intact.
      if (useDraftChoice.getState().model === restored.model) useDraftChoice.setState({ model: before.model, reasoning: before.reasoning });
    };
  }, [restored]);
  // The coding row's folder (Hermes' status stack): read again when a job here ends and when the window comes back.
  const gitKey = folderKey({ project: project ?? undefined, conversation: id ?? undefined });
  useEffect(() => {
    if (!running) void refreshStatus(gitKey);
  }, [running, gitKey]);
  useEffect(() => {
    const again = () => void refreshStatus(gitKey);
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [gitKey]);

  // The chat's draft, as today's (Chat.svelte saveDraft 4051): written 500 ms after the last change, and at once
  // when the composer goes (another chat, a new chat's address); a send empties it. Unlike today's, it outlives
  // the window and keeps a text of any length.
  const writeDraft = (key = storage) => {
    const local = !id && !temporaryOn && text.trim() && model && localDraftModel(selected);
    saveDraft(key, text);
    saveChips(key, {
      files: readyFiles(files),
      refs,
      skills,
      ...(chosen ? { selection: chosen } : {}),
      ...savedWeb,
      ...(local ? { localModel: { id: local.id, name: local.name, quant: local.quant ?? null, reasoning } } : {}),
    });
  };
  const pendingDraft = useRef<(() => void) | null>(null);
  useEffect(() => {
    // The empty box after Send needs no write. New typing, even before the reply, is a new draft.
    pendingDraft.current = sending && !text && !files.length && !refs.length && !skills.length ? null : writeDraft;
    const timer = setTimeout(() => {
      pendingDraft.current?.();
      pendingDraft.current = null;
    }, 500);
    return () => clearTimeout(timer);
  });
  useEffect(() => () => pendingDraft.current?.(), []);
  // The field's blur closes the pickers a moment later (a click in a list lands first); a composer that goes clears
  // it, so it never runs after (rc.6 check.sh: it ran after the test's window was gone, «window is not defined»).
  const blurTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(blurTimer.current), []);
  useEffect(() => {
    const flush = () => pendingDraft.current?.();
    window.addEventListener(FLUSH_DRAFT_EVENT, flush);
    return () => window.removeEventListener(FLUSH_DRAFT_EVENT, flush);
  }, []);
  // A new or opened chat, and a window over the chat that closed: the keyboard here, the caret after the draft.
  useEffect(() => {
    focusAtEnd(area.current);
  }, [id]);
  useEffect(() => {
    const take = () => focusAtEnd(area.current);
    window.addEventListener(COMPOSER_FOCUS_EVENT, take);
    return () => window.removeEventListener(COMPOSER_FOCUS_EVENT, take);
  }, []);
  useEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 320) + "px";
  }, [text]);
  // After a call the keyboard goes back to the message box.
  const wasInCall = useRef(false);
  useEffect(() => {
    if (wasInCall.current && !inCall) area.current?.focus();
    wasInCall.current = inCall;
  }, [inCall]);

  const addFiles = (list: FileList | File[]) => {
    for (const f of Array.from(list)) {
      const key = newId();
      setFiles((x) => [...x, { key, name: f.name, size: f.size, status: "uploading" }]);
      // A new temporary chat's file names it, so the chat is made now (once for all the files).
      (id || !temporary ? Promise.resolve(id ?? undefined) : ensureTemporaryId())
        .then((cid) => api().upload(f, f.name, cid))
        .then((a) => {
          rememberAttachment(a);
          setFiles((x) => x.map((p) => (p.key === key ? { ...p, status: "ready", id: a.id, media: a.media_type } : p)));
        })
        .catch((e) => setFiles((x) => x.map((p) => (p.key === key ? { ...p, status: "failed", error: errorText(e) } : p))));
    }
  };
  // A web page named with «#»: a chip that waits while the host reads it, as an uploading file does.
  const attachPage = (url: string) => {
    const key = newId();
    setFiles((x) => [...x, { key, name: url, size: 0, status: "uploading" }]);
    (id || !temporary ? Promise.resolve(id ?? undefined) : ensureTemporaryId())
      .then((cid) => api().attachUrl(url, cid))
      .then((a) => {
        rememberAttachment(a);
        setFiles((x) => x.map((p) => (p.key === key ? { ...p, name: a.name, size: a.size, status: "ready", id: a.id } : p)));
      })
      .catch((e) => setFiles((x) => x.map((p) => (p.key === key ? { ...p, status: "failed", error: errorText(e) } : p))));
  };
  useEffect(() => {
    const on = (e: Event) => {
      const next = (e as CustomEvent<string>).detail;
      setCheckDraft(e instanceof CheckDraft ? e : null);
      setText(next);
      const el = area.current;
      if (!el) return;
      el.focus();
      requestAnimationFrame(() => el.setSelectionRange(next.length, next.length));
    };
    window.addEventListener(COMPOSE_EVENT, on);
    return () => window.removeEventListener(COMPOSE_EVENT, on);
  }, []);
  useEffect(() => {
    const on = ({ detail }: CustomEvent<File[]>) => {
      if (Array.isArray(detail) && detail.every((f) => f instanceof File)) addFiles(detail);
    };
    window.addEventListener(FILES_EVENT, on);
    return () => window.removeEventListener(FILES_EVENT, on);
  });

  const setChoice = (patch: Partial<Choice>) => choose(conversation, patch);

  const uploading = files.some((f) => f.status === "uploading");
  // The host may start project work from this message. Never silently omit a failed upload.
  const missingInput = files.some((f) => f.status === "failed");
  const canSend = !!text.trim() && !uploading && !sending && !missingInput;
  const varFields = useChatVariableFields(conversation, model ?? models?.default ?? null);
  const [varsOpen, setVarsOpen] = useState(false);
  const draftVars = useDraftVariables((s) => s.values);

  // Terminal and agent output can only be quoted in this live composer. Keep the latest keystrokes
  // and chips, and never turn a reviewed check into a different request.
  useLayoutEffect(() => {
    if (!id || sending || inCall || checkDraft || promptForm || varsOpen || conversation?.archived) return;
    const target = {
      id, project,
      append(block: string) {
        setAt(null);
        setTrig(null);
        setText(current => current ? current + "\n\n" + block : block);
        requestAnimationFrame(() => focusAtEnd(area.current));
      },
    };
    useDraftAppender.setState({ target });
    return () => {
      if (useDraftAppender.getState().target === target) useDraftAppender.setState({ target: null });
    };
  }, [id, project, sending, inCall, checkDraft, promptForm, varsOpen, conversation?.archived]);

  useEffect(() => {
    if (conversation || temporary || inCall) return;
    const open = () => setExamplesOpen(true);
    window.addEventListener(OPEN_EXAMPLES, open);
    return () => window.removeEventListener(OPEN_EXAMPLES, open);
  }, [conversation, temporary, inCall]);

  const idle = !running && !sending && !inCall && !text && !files.length && !refs.length && !skills.length && !promptForm && !varsOpen;
  useLayoutEffect(() => {
    if (!conversation || !idle) return;
    const sender = {
      id: conversation.id,
      async send(text: string, parentId: string, projectJob?: boolean) {
        setSending(true);
        try {
          await submit(conversation, { text, parentId, projectJob, webSearch: web, toolIds: hasTools && tools ? (connectorsOff ? toolIds : sentIds(tools, toolIds)) : null });
        } finally {
          setSending(false);
        }
      },
    };
    useIdleComposer.setState({ sender });
    return () => {
      if (useIdleComposer.getState().sender === sender) useIdleComposer.setState({ sender: null });
    };
  }, [conversation, idle, web, hasTools, tools, toolIds, connectorsOff]);

  const send = async () => {
    if (!canSend) return;
    // Today's rule: with no value and no default in any field, or a required one empty, the form comes first.
    if (varFields.length && formOf(varFields, valuesFor(conversation)).waits) return setVarsOpen(true);
    const check = checkDraft;
    const reviewed = check && check.detail === text && !files.length && !refs.length && !skills.length;
    if (reviewed && (check.origin.chat !== id || check.origin.project !== project ||
      check.origin.parent !== conversation?.current_message_id)) {
      return toast(t("Review this check again in the current chat."));
    }
    setSending(true);
    // The draft goes with the message: nothing typed before it is written again when the composer goes.
    pendingDraft.current = null;
    const stillSelected = watchSelection();
    setText("");
    setFiles([]);
    setRefs([]);
    setSkills([]);
    // What is stored is what is being sent; a refused send writes it back.
    saveDraft(storage, "");
    // A saved chat may unmount before this request returns. Its Web choice survives the send.
    saveChips(storage, { files: [], refs: [], ...(id ? savedWeb : {}) });
    try {
      await submit(conversation, {
        text,
        ...(reviewed ? { checkJob: check.origin.job, parentId: check.origin.parent ?? undefined } : {}),
        attachments: files.filter((f) => f.status === "ready" && f.id).map((f) => f.id!),
        references: refs.map(sentRef),
        skills: hasSkills ? skills.map((k) => k.id) : [],
        webSearch: reviewed ? false : web,
        webManual,
        toolIds: hasTools && tools ? (connectorsOff ? toolIds : sentIds(tools, toolIds)) : null,
      });
      if (check) setCheckDraft((current) => current === check ? null : current);
    } catch (e) {
      // A newer draft may have replaced this one during the request.
      if ((id || (stillSelected() && useDraftChoice.getState().project === project)) && !area.current?.value) {
        setText(text);
        setFiles(files);
        setRefs(refs);
        setSkills(skills);
        writeDraft();
      }
      toast(errorText(e));
    } finally {
      setSending(false);
    }
  };

  // Today's handleForkChat (Chat.svelte 3041): the branch the person sees, from its last message, into a new
  // chat that opens; never while an answer runs.
  const forkChat = () => {
    const c = useStore.getState().conv;
    if (!id || !c || c.conversation.id !== id) return;
    const last = visibleBranch(c.messages, c.conversation.current_message_id).at(-1);
    if (!last) return toast(t("No chat to fork"));
    if (running) return toast(t("Wait for the current response to finish before forking."));
    api()
      .fork(id, { message_id: last.id, id: newId() })
      .then(
        (n) => {
          navigate(n.id);
          toast(t("Chat forked"));
        },
        (e) => toast(errorText(e)),
      );
  };

  // Today's replaceSlashRangeWithPrompt (MessageInput.svelte 631): the prompt's tags are filled in the page, its
  // text takes the «/word»'s place, and its own {{variables}} open the Input Variables form.
  const pickPrompt = async (p: PromptItem, at: Trigger) => {
    setTrig(null);
    const person = (useStore.getState().settings?.person ?? {}) as Partial<Profile>;
    const filled = await fillTags(p.content, {
      now: new Date(),
      language: lang === "it" ? "it-IT" : "en-US",
      person: { name: person.name, email: person.email, bio: person.bio, gender: person.gender, birth_date: person.birth_date },
      clipboard: () => navigator.clipboard.readText(),
      location: () =>
        new Promise((ok, no) => navigator.geolocation.getCurrentPosition((g) => ok(`${g.coords.latitude.toFixed(3)}, ${g.coords.longitude.toFixed(3)} (lat, long)`), no)),
    });
    if (filled.failed.includes("clipboard")) toast(t("Failed to read clipboard contents"));
    if (filled.failed.includes("location")) toast(t("Location access not allowed"));
    const r = replaceTrigger(area.current?.value ?? text, at, filled.text);
    setText(r.text);
    requestAnimationFrame(() => {
      area.current?.focus();
      area.current?.setSelectionRange(r.caret, r.caret);
    });
    const fields = promptFields(filled.text);
    if (fields.length) setPromptForm(fields);
  };

  // A command takes its «/word» out of the box and does what today's does: Fork forks the branch, Status opens
  // the panel above the box, Model the model menu, Settings the Settings window; a Prompt puts its text there.
  const pickCommand = (p: CommandPick, at: Trigger) => {
    if (p.type === "prompt") return void pickPrompt(p.prompt, at);
    if (p.type === "skill") {
      // Today's «$» mention: the skill's name in the message, here a chip beside the text, each skill once.
      const r = replaceTrigger(text, at, "");
      setText(r.text);
      setTrig(null);
      setSkills((x) => (x.some((k) => k.id === p.skill.id) ? x : [...x, { id: p.skill.id, name: p.skill.name }]));
      // The sent question shows it by this name (B11).
      rememberSkillNames([p.skill]);
      requestAnimationFrame(() => area.current?.setSelectionRange(r.caret, r.caret));
      return;
    }
    if (p.type === "knowledge") {
      // Today's «#» pick (MessageInput.svelte onSelect knowledge): the «#word» goes and the item joins the message.
      const r = replaceTrigger(text, at, "");
      setText(r.text);
      setTrig(null);
      const { kind, id: kid, name } = p.item;
      setRefs((x) => (x.some((y) => "kind" in y && y.kind === kind && y.id === kid) ? x : [...x, { kind, id: kid, name, title: name }]));
      requestAnimationFrame(() => area.current?.setSelectionRange(r.caret, r.caret));
      return;
    }
    if (p.type === "web") {
      // Today's «#https://…» pick: an address the parser refuses stays typed and says so; else the page is read now
      // and attached, as «+» › Attach a web page does.
      if (!isValidHttpUrl(p.url)) return toast(t("Oops! Looks like the URL is invalid. Please double-check and try again."));
      const r = replaceTrigger(text, at, "");
      setText(r.text);
      setTrig(null);
      attachPage(p.url);
      requestAnimationFrame(() => area.current?.setSelectionRange(r.caret, r.caret));
      return;
    }
    const r = replaceTrigger(text, at, "");
    setText(r.text);
    setTrig(null);
    if (p.id === "temporary") setTemporary(!temporaryOn);
    else if (p.id === "model") setModelOpen(true);
    else if (p.id === "settings") runCommand("settings");
    else if (p.id === "status") setStatusFor(id);
    else forkChat();
    requestAnimationFrame(() => area.current?.setSelectionRange(r.caret, r.caret));
  };

  const stop = async () => {
    if (!id) return;
    setStopFor(runningKey);
    try {
      await api().stop(id, CLIENT_ID);
    } catch (e) {
      setStopFor(null);
      toast(errorText(e));
    }
  };

  // A model's levels are its own (1.25.0): the chat's level goes to the nearest one the next model has.
  const carried = (next: string | null) => {
    const levels = (u: TurnModel | null) => (u && (u.kind === "chosen" || u.kind === "default") ? (u.model?.reasoning ?? []) : []);
    return nearestLevel(reasoning, levels(use), levels(turnModel(models, next)));
  };
  // The composer picker explicitly retargets the current draft. Never overwrite another unsent
  // draft already at the destination: show it instead, keeping the source in its own project.
  const pickProject = (next: string | null) => {
    if (conversation || next === project) return;
    const target = draftKey(null, next);
    const dest = chipsOf(target);
    const occupied = uploadingDrafts.has(target) || draftOf(target) || dest.files.length || dest.refs.length || dest.skills?.length || dest.selection || dest.web !== undefined;
    if (!occupied && !sending && !uploading && movePendingDraft(project, next)) {
      pendingDraft.current = null;
      writeDraft(target);
      saveDraft(storage, "");
      saveChips(storage, { files: [], refs: [] });
    }
    // A project added since the sidebar's last refresh may be named only by the open menu.
    if (next && !useHostProjects.getState().names[next]) void refreshProjects();
    setChoice({ project: next });
  };
  const projectMenu = <ProjectMenu project={project} fixed={!!conversation} onChange={pickProject} />;
  const pickModel = (m: string | null) => {
    setChoice({ model: m, reasoning: carried(m) });
    const next = onModelChange(models?.models, m, chosen ?? NO_SELECTION);
    setChosen(next.selection);
    if (!webManual && next.web !== undefined) setWeb({ web: next.web, webManual: false });
  };
  const modelMenus = (
    <>
      <ModelMenu open={modelOpen} onOpenChange={setModelOpen} models={models?.models ?? []} fallback={models?.default ?? null} value={model} use={use} onChange={pickModel} />
      <LevelMenu use={use} value={reasoning} onChange={(r) => setChoice({ reasoning: r })} />
    </>
  );
  if (inCall)
    return (
      <div className="mx-auto w-full px-4 pb-4" style={{ maxWidth: lockedWidth(width) }}>
        <CallPanel />
      </div>
    );
  return (
    <div className="mx-auto w-full px-4 pb-4" style={{ maxWidth: lockedWidth(width) }} data-composer-style={style}>
      {examplesOpen && !conversation && !temporary && (
        <TryArc models={models?.models ?? []} selected={selected} idle={idle}
          onClose={() => setExamplesOpen(false)}
          onUse={(next, prompt) => {
            if (!idle) return;
            pickModel(next);
            setWeb({ web: false, webManual: true });
            setText(prompt);
            setExamplesOpen(false);
            requestAnimationFrame(() => focusAtEnd(area.current));
          }}
        />
      )}
      {statusFor && statusFor === id && hasMessages && <StatusPanel conversationId={id} onClose={() => setStatusFor(null)} />}
      <LivePill conversationId={id ?? null} />
      {scope && <Assignments key={"agent:" + scope.conversation + ":" + scope.project} {...scope} open={panel?.kind === "delegate"}
        assignment={panel?.assignment}
        localModel={selected?.available && selected.slot && !selected.cloud && !selected.base ? selected : null}
        show={assignment => setPanel({ kind: "delegate", project: scope.project, assignment })} close={() => setPanel(null)} />}
      {scope && panel?.kind === "notes" && <ProjectNotes key={"notes:" + scope.project} {...scope} memory={memory}
        close={() => setPanel(null)} />}
      {/* Settings › Appearance › Project selector: Codex's strip above the box, on this Mac. */}
      {style === "codex" && (
        <div className="mx-3 -mb-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-t-[14px] bg-panel px-3 pt-1.5 pb-3.5 text-[12.5px] text-muted">
          <span className="inline-flex shrink-0 items-center gap-1.5">
            <Laptop size={14} />
            {t("This Mac")}
          </span>
          {projectMenu}
        </div>
      )}
      {/* Files dropped here reach addFiles through the view's own drop handler (FILES_EVENT), once. */}
      <div data-composer-frame="" data-temporary={temporary || undefined} className={cx("relative rounded-2xl border border-line bg-raised shadow-sm focus-within:border-accent/60", temporary && "border-dashed")}>
        {/* The folder's branch and changes, with its git menu (a new worktree opens a new chat working in it). */}
        <CodingRow project={project ?? undefined} conversation={id ?? undefined} onOpenWorktree={(p) => newChatIn(chatId(p))} />
        {missingInput && <p role="alert" className="px-3 pt-2 text-[12.5px] text-bad">{t("Remove failed attachments before sending. You can then attach them again.")}</p>}
        {(files.length > 0 || refs.length > 0 || skills.length > 0) && (
          <div className="flex flex-wrap gap-1.5 px-3 pt-2.5">
            {files.map((f) => (
              <span key={f.key} className={cx("inline-flex max-w-60 items-center gap-1.5 rounded-md border px-2 py-1 text-[12px]", f.status === "failed" ? "border-bad/50 text-bad" : "border-line bg-panel")} title={f.error ?? f.name}>
                {f.status === "uploading" ? <Loader2 size={12} className="arc-spin" /> : <ChipIcon file={f} />}
                <span className="truncate">{f.name}</span>
                <span className="text-faint">{bytes(f.size)}</span>
                <button type="button" aria-label={t("Remove {name}", { name: f.name })} onClick={() => setFiles((x) => x.filter((p) => p.key !== f.key))} className="text-faint hover:text-ink">
                  <X size={12} />
                </button>
              </span>
            ))}
            {refs.map((r) => (
              <span key={refKey(r)} title={"path" in r ? r.path : r.title} className="inline-flex max-w-60 items-center gap-1.5 rounded-md border border-line bg-panel px-2 py-1 text-[12px]">
                {refIcon(r)}
                <span className="truncate">{r.title}</span>
                <button type="button" aria-label={t("Remove {name}", { name: r.title })} onClick={() => setRefs((x) => x.filter((p) => p !== r))} className="text-faint hover:text-ink">
                  <X size={12} />
                </button>
              </span>
            ))}
            {skills.map((k) => (
              <span key={`skill:${k.id}`} title={k.id} className="inline-flex max-w-60 items-center gap-1.5 rounded-md border border-line bg-panel px-2 py-1 text-[12px]">
                <Box size={12} />
                <span className="truncate">{k.name}</span>
                <button type="button" aria-label={t("Remove {name}", { name: k.name })} onClick={() => setSkills((x) => x.filter((p) => p.id !== k.id))} className="text-faint hover:text-ink">
                  <X size={12} />
                </button>
              </span>
            ))}
          </div>
        )}
        {trig && <CommandMenu trigger={trig} skills={hasSkills} knowledge={hasKnowledge} folders={hasFolders} scope={{ temporary: canTemporary, fork: canFork, status: hasMessages }} forkDisabled={running} temporaryOn={temporaryOn} keysRef={commandKeys} onClose={() => setTrig(null)} onPick={(p) => pickCommand(p, trig)} />}
        {at && id && (
          <FilePicker
            conversationId={id}
            query={at.q}
            keysRef={pickerKeys}
            onClose={() => setAt(null)}
            onPick={(path) => {
              const r = replaceAt(text, at);
              setText(r.text);
              setAt(null);
              setRefs((x) => (x.some((y) => "path" in y && y.path === path) ? x : [...x, { path, title: path.split("/").pop() ?? path }]));
              requestAnimationFrame(() => {
                area.current?.focus();
                area.current?.setSelectionRange(r.caret, r.caret);
              });
            }}
          />
        )}
        <textarea
          ref={area}
          value={text}
          onChange={(e) => {
            setCheckDraft(null);
            setText(e.target.value);
            ping();
            setAt(id ? atQuery(e.target.value, e.target.selectionStart) : null);
            const q = triggerQuery(e.target.value, e.target.selectionStart);
            setTrig(q?.char === "/" || (q?.char === "$" && hasSkills) || (q?.char === "#" && hasKnowledge) ? q : null);
          }}
          onBlur={() => {
            clearTimeout(blurTimer.current);
            blurTimer.current = setTimeout(() => (setAt(null), setTrig(null)), 150);
          }}
          onPaste={(e) => {
            if (e.clipboardData.files.length) {
              e.preventDefault();
              addFiles(e.clipboardData.files);
            }
          }}
          onKeyDown={(e) => {
            if (trig && commandKeys.current?.(e)) return;
            if (at && pickerKeys.current?.(e)) return;
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            } else if (e.key === "Escape" && running) {
              // Open WebUI's Esc (0.5, MessageInput.svelte): it stops the answer from the message box, with or
              // without a draft, which stays. An open «/ @ $ #» list took the key above (B7).
              e.preventDefault();
              void stop();
            }
          }}
          rows={1}
          placeholder={conversation ? t("Reply to Arc") : t("Ask Arc anything, or describe a project")}
          aria-label={t("Message")}
          autoCorrect="off"
          autoCapitalize="off"
          autoComplete="off"
          spellCheck={false}
          data-gramm="false"
          className="block max-h-80 min-h-[52px] w-full resize-none bg-transparent px-4 pt-3.5 pb-1 text-[14.5px] leading-relaxed outline-none placeholder:text-faint"
        />
        <div className="@container flex items-center gap-1 px-2 pb-2">
          <PlusMenu
            projectAction={scope ? kind => setPanel({ kind, project: scope.project }) : null}
            memory={hasMemory ? { on: memory, set: (on) => setMemory(conversation, on) } : null}
            tools={hasTools && tools?.length ? { list: tools, on: toolsOn(tools, toolIds),
              mode: toolsOn(tools, toolIds).includes("earendel-connettori") ? "on"
                : connectorsOff || sentIds(tools, toolIds) !== null ? "off" : "named",
              namedAllowed: sentIds(tools, toggled(tools, toolIds, "earendel-connettori", false)) === null, cloud: use?.kind === "cloud" || (use?.kind === "chosen" && !!use.model.cloud), set: (tid, on) => {
              // An explicit opt-out must survive the round trip back to the default menu.
              if (tid === "earendel-connettori") setConnectorsOff(!on);
              setToolIds(toggled(tools, toolIds, tid, on === true));
            } } : null} onFiles={addFiles} onAttached={(a) => setFiles((x) => [...x, { key: a.id, name: a.name, size: a.size, status: "ready", id: a.id }])} onRef={(r) => setRefs((x) => (x.some((y) => refKey(y) === refKey(r)) ? x : [...x, r]))} conversationId={id} />
          <Tip text={web ? t("Web search is on for this message") : t("Web search is off")}>
            <button
              type="button"
              aria-pressed={web}
              aria-label={t("Web search")}
              onClick={() => setWeb({ web: !web, webManual: true })}
              className={web ? activeCircle : cx(toggleCircle, "border-transparent text-muted hover:bg-panel")}
            >
              <Globe size={15} />
            </button>
          </Tip>
          {hasMemory && memory && (
            <Tip text={t("Personal memory on · Turn off for this chat")}>
              <button
                type="button"
                aria-pressed={true}
                aria-label={t("Personal memory on · Turn off for this chat")}
                onClick={() => setMemory(conversation, false)}
                className={activeCircle}
              >
                <BookUser size={15} />
              </button>
            </Tip>
          )}
          <div className="ml-auto flex items-center gap-1">
            {style === "codex" && modelMenus}
            {varFields.length > 0 && <ChatVariablesButton onOpen={() => setVarsOpen(true)} />}
            {promptForm && (
              <ChatVariablesDialog
                fields={promptForm}
                start={formOf(promptForm, {}).start}
                title={t("Input Variables")}
                description={t("Values this prompt uses.")}
                onSave={(values) => setText((x) => replaceVariables(x, values))}
                onClose={() => {
                  setPromptForm(null);
                  requestAnimationFrame(() => area.current?.focus());
                }}
              />
            )}
            {varsOpen && (
              <ChatVariablesDialog
                fields={varFields}
                start={formOf(varFields, conversation ? valuesFor(conversation) : draftVars).start}
                onSave={(values) => void saveVariables(conversation?.id ?? null, values)}
                onClose={() => {
                  setVarsOpen(false);
                  requestAnimationFrame(() => area.current?.focus());
                }}
              />
            )}
            <Dictate
              onWords={(words) => {
                const el = area.current;
                const r = insertDictated(el?.value ?? text, words, el && document.activeElement === el ? el.selectionStart : null);
                setText(r.text);
                ping();
                requestAnimationFrame(() => {
                  area.current?.focus();
                  area.current?.setSelectionRange(r.caret, r.caret);
                });
              }}
            />
            <CallButton conversation={conversation} />
            {running && (
              <Tip text={t("Stop (Esc)")}>
                <button type="button" onClick={stop} disabled={stopping} aria-label={t("Stop")} className="inline-flex h-8 w-8 items-center justify-center rounded-full bg-ink text-bg disabled:opacity-50">
                  {stopping ? <Loader2 size={14} className="arc-spin" /> : <Square size={12} fill="currentColor" />}
                </button>
              </Tip>
            )}
            {(!running || text.trim()) && (
              <Tip text={running ? t("Send (it waits for the current answer, or goes to the running project)") : t("Send (Enter)")}>
                <button type="button" onClick={send} disabled={!canSend} aria-label={t("Send")} className="inline-flex h-8 w-8 items-center justify-center rounded-full bg-accent text-bg disabled:opacity-35">
                  {sending ? <Loader2 size={15} className="arc-spin" /> : <ArrowUp size={16} />}
                </button>
              </Tip>
            )}
          </div>
        </div>
      </div>
      {/* Claude's row below the box: the project on the left, the model and its reasoning on the right. */}
      {style === "claude" && (
        <div className="flex flex-wrap items-center gap-1 px-1 pt-1">
          {projectMenu}
          {/* The model's name gives way before its level: the level and the chevron always fit (7.5rem, «· Automatico»). */}
          <div className="ml-auto flex min-w-30 flex-1 items-center justify-end gap-1">{modelMenus}</div>
        </div>
      )}
    </div>
  );
}

type ComposerTools = { list: ToolEntry[]; on: string[]; mode: "off" | "named" | "on"; namedAllowed: boolean; cloud: boolean; set: (id: string, on: boolean | "named") => void };

function ConnectorChoices({ tools }: { tools: ComposerTools }) {
  const t = useT();
  const choices = [
    { id: "named", label: t("Named apps only") },
    { id: "on", label: t("All enabled connectors") },
    { id: "off", label: t("Off|connectors") },
  ];
  return <>
    <DropdownMenu.RadioGroup value={tools.mode} onValueChange={v => tools.set("earendel-connettori", v === "named" ? "named" : v === "on")}>
      {choices.map(({ id, label }) => <DropdownMenu.RadioItem key={id} value={id}
        disabled={id === "named" && !tools.namedAllowed} className={cx(menuItem, "data-disabled:opacity-50")}>
        <span className="w-4"><DropdownMenu.ItemIndicator><Check size={14}/></DropdownMenu.ItemIndicator></span>{label}
      </DropdownMenu.RadioItem>)}
    </DropdownMenu.RadioGroup>
    {!tools.namedAllowed && <DropdownMenu.Label className="max-w-60 px-2 py-1 text-[12px] text-muted">{t("Named apps require the default selection of other tools.")}</DropdownMenu.Label>}
  </>;
}

function PlusMenu({
  projectAction,
  memory,
  tools,
  onFiles,
  onAttached,
  onRef,
  conversationId,
}: {
  projectAction: ((kind: ProjectAction["kind"]) => void) | null;
  memory: { on: boolean; set: (on: boolean) => void } | null;
  /** Arc's tools (1.53.0): a tool that reads what stays on this Mac is greyed on a cloud model. */
  tools: ComposerTools | null;
  onFiles: (f: FileList) => void;
  onAttached: (a: Attachment) => void;
  onRef: (r: Ref) => void;
  conversationId: string | null;
}) {
  const t = useT();
  const input = useRef<HTMLInputElement>(null);
  const [dialog, setDialog] = useState<null | "url" | "chat">(null);
  const add = useRef<HTMLButtonElement>(null);
  const offTrigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const field = input.current!;
    const pick = () => {
      // WebKit can silently ignore a click from the native menu. Keep the same action
      // available under + until the user selects files, cancels or dismisses the menu.
      setOpen(true);
      try {
        field.click();
      } catch {
        // A rejected click also leaves the menu available.
      }
    };
    const close = () => setOpen(false);
    window.addEventListener("earendel:pick-files", pick);
    field.addEventListener("cancel", close);
    return () => {
      window.removeEventListener("earendel:pick-files", pick);
      field.removeEventListener("cancel", close);
    };
  }, []);
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        onChange={(e) => {
          setOpen(false);
          if (e.target.files) onFiles(e.target.files);
          e.target.value = "";
        }}
      />
      <DropdownMenu.Root open={open} onOpenChange={setOpen}>
        <Tip text={projectAction ? t("Attachments, delegation and project memory") : t("Add files, a web page or another chat")}>
          <DropdownMenu.Trigger asChild>
            <button ref={add} type="button" aria-label={t("Add")} className="inline-flex h-8 w-8 items-center justify-center rounded-lg text-muted hover:bg-panel hover:text-ink">
              <Plus size={17} />
            </button>
          </DropdownMenu.Trigger>
        </Tip>
        <DropdownMenu.Portal>
          <DropdownMenu.Content side="top" align="start" sideOffset={6} className={menuContent}>
            <MenuItem onSelect={() => input.current?.click()}>
              <FileUp size={15} />
              {t("Upload files from this Mac")}
            </MenuItem>
            <MenuItem onSelect={() => setDialog("url")}>
              <Link2 size={15} />
              {t("Attach a web page")}
            </MenuItem>
            <MenuItem onSelect={() => setDialog("chat")}>
              <MessagesSquare size={15} />
              {t("Reference another chat")}
            </MenuItem>
            {projectAction && <>
              <DropdownMenu.Separator className="my-1 h-px bg-line" />
              <MenuItem onSelect={() => projectAction("delegate")}>
                <SendHorizontal size={15} />{t("Delegate")}
              </MenuItem>
              <MenuItem onSelect={() => projectAction("notes")}>
                <BookMarked size={15} />{t("Project memory")}
              </MenuItem>
            </>}
            {memory && (
              <>
                <DropdownMenu.Separator className="my-1 h-px bg-line" />
                <DropdownMenu.CheckboxItem checked={memory.on} onCheckedChange={(on) => memory.set(on)} title={t("Use and update personal memory in this chat")} className={menuItem}>
                  <BookUser size={15} />
                  <span className="flex-1">{t("Personal memory")}</span>
                  <span className="w-4">{memory.on && <Check size={14} />}</span>
                </DropdownMenu.CheckboxItem>
              </>
            )}
            {tools && (
              <>
                <DropdownMenu.Separator className="my-1 h-px bg-line" />
                <DropdownMenu.Label className="px-2 pt-1 pb-0.5 text-[11.5px] text-faint">{t("Tools")}</DropdownMenu.Label>
                {tools.list.map((tool) => {
                  const off = tools.cloud && tool.local_only;
                  const on = tools.on.includes(tool.id) && !off;
                  if (tool.id === "earendel-connettori" && !off) {
                    return <DropdownMenu.Sub key={tool.id}>
                      <DropdownMenu.SubTrigger className={menuItem}>
                        <Wrench size={15} /><span className="flex-1">{tool.name}</span>
                        <span className="text-[12px] text-muted">{tools.mode === "named" ? t("Named apps only") : tools.mode === "on" ? t("On") : t("Off|connectors")}</span>
                        <ChevronRight size={14} aria-hidden />
                      </DropdownMenu.SubTrigger>
                      <DropdownMenu.Portal>
                        <DropdownMenu.SubContent className={menuContent} sideOffset={4} collisionPadding={10}>
                          <ConnectorChoices tools={tools} />
                        </DropdownMenu.SubContent>
                      </DropdownMenu.Portal>
                    </DropdownMenu.Sub>;
                  }
                  return (
                    <DropdownMenu.CheckboxItem
                      key={tool.id}
                      checked={on}
                      disabled={off}
                      onSelect={(e) => e.preventDefault()}
                      onCheckedChange={(v) => tools.set(tool.id, v)}
                      title={off ? t("Not offered to a cloud model: it reads what stays on this Mac.") : tool.description}
                      className={cx(menuItem, off && "opacity-50")}
                    >
                      <Wrench size={15} />
                      <span className="flex-1">{tool.name}</span>
                      <span className="w-4">{on && <Check size={14} />}</span>
                    </DropdownMenu.CheckboxItem>
                  );
                })}
              </>
            )}
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
      {tools && !tools.cloud && tools.mode === "off" && tools.list.some(tool => tool.id === "earendel-connettori") && (
        <DropdownMenu.Root>
          <Tip text={t("Connectors off")}>
            <DropdownMenu.Trigger asChild>
              <button type="button" ref={offTrigger} aria-label={t("Connectors off")}
                className="inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-full bg-panel px-2.5 text-[12px] font-medium text-muted hover:text-ink">
                <Link2Off size={14} aria-hidden />
                <span className="hidden @[420px]:inline">{t("Connectors off")}</span>
              </button>
            </DropdownMenu.Trigger>
          </Tip>
          <DropdownMenu.Portal>
            <DropdownMenu.Content side="top" align="start" sideOffset={6} collisionPadding={10} className={menuContent}
              onCloseAutoFocus={e => {
                if (!add.current || offTrigger.current) return;
                e.preventDefault();
                add.current.focus();
              }}>
              <ConnectorChoices tools={tools} />
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      )}
      {dialog === "url" && <UrlDialog conversationId={conversationId} onAttached={onAttached} onClose={() => setDialog(null)} />}
      {dialog === "chat" && <ChatPicker exclude={conversationId} onPick={(r) => { onRef(r); setDialog(null); }} onClose={() => setDialog(null)} />}
    </>
  );
}

function UrlDialog({ conversationId, onAttached, onClose }: { conversationId: string | null; onAttached: (a: Attachment) => void; onClose: () => void }) {
  const t = useT();
  const [url, setUrl] = useState("https://");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setErr(null);
    try {
      const cid = conversationId ?? (useTemporary.getState().on && supports(useStore.getState().system?.protocol, "temporary") ? await ensureTemporaryId() : undefined);
      const a = await api().attachUrl(url.trim(), cid);
      rememberAttachment(a);
      onAttached(a);
      onClose();
    } catch (e) {
      setErr(errorText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog width={480} title={t("Attach a web page")} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
        <input autoFocus value={url} onChange={(e) => setUrl(e.target.value)} type="url" autoCorrect="off" spellCheck={false} className="w-full rounded-md border border-edge bg-bg px-2.5 py-2 text-[13px] outline-none focus:border-accent" aria-label={t("Address")} />
        <p className="mt-1.5 text-[12px] text-faint">{t("Earendel reads the page now and keeps its text with this chat.")}</p>
        {err && <p className="mt-1.5 text-[12.5px] text-bad">{err}</p>}
        <div className="mt-3 flex justify-end gap-2">
          <Button variant="quiet" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" type="submit" disabled={busy || !/^https?:\/\/\S+\.\S+/.test(url.trim())}>
            {busy && <Loader2 size={13} className="arc-spin" />}
            {t("Attach")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function ChatPicker({ exclude, onPick, onClose }: { exclude: string | null; onPick: (r: Ref) => void; onClose: () => void }) {
  const t = useT();
  const all = useStore((s) => s.app.conversations);
  const [q, setQ] = useState("");
  const list = Object.values(all)
    .filter((c) => c.id !== exclude && !c.archived && c.title.toLowerCase().includes(q.toLowerCase()))
    .sort((a, b) => b.updated_at - a.updated_at)
    .slice(0, 50);
  return (
    <Dialog width={480} title={t("Reference another chat")} onClose={onClose}>
      <input autoFocus value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Filter by title")} className="mb-2 w-full rounded-md border border-edge bg-bg px-2.5 py-2 text-[13px] outline-none focus:border-accent" />
      <ul className="max-h-72 overflow-auto">
        {list.map((c) => (
          <li key={c.id}>
            <button type="button" onClick={() => onPick({ conversation_id: c.id, title: c.title })} className="w-full truncate rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-panel">
              {c.title}
            </button>
          </li>
        ))}
        {!list.length && <li className="px-2 py-1.5 text-[13px] text-faint">{t("No chats match.")}</li>}
      </ul>
    </Dialog>
  );
}



function ModelMenu({ open, onOpenChange, models, fallback, value, use, onChange }: { open: boolean; onOpenChange: (open: boolean) => void; models: ModelChoice[]; fallback: string | null; value: string | null; use: TurnModel | null; onChange: (m: string | null) => void }) {
  // Which level is in memory changes with every answer and job: read again on each opening, by click,
  // key or «/model» (rc.8 said «in memory» of Arc Heavy an hour after the engine swapped it for Arc Light).
  // Until the list read at this opening arrives, a row says nothing about memory: the list from before may name a
  // model that has left (rc.20, 2026-12-11: «Qwen4 35B-A3B · in memory» after Qwen4 left; the host's list takes up to 3 s).
  const [fresh, setFresh] = useState(false);
  useEffect(() => {
    if (!open) return;
    let live = true;
    void refreshModels().then((ok) => live && setFresh(ok));
    return () => {
      // Closed: the next opening starts from «not read yet».
      live = false;
      setFresh(false);
    };
  }, [open]);
  const t = useT();
  // The menu names the model the turn answers with (state/turnModel.ts): a model the Mac does not have shows
  // the default that answers instead (N7.10, today's heavy-discovery.js); a cloud choice shows its own id.
  const current = use?.kind === "chosen" ? use.model : null;
  const auto = models.find((m) => m.id === fallback);
  const named = (name: (m: ModelChoice) => string) =>
    use?.kind === "chosen" ? name(use.model) : use?.kind === "cloud" || use?.kind === "unlisted" ? displayModel(use.id) : use?.model ? t("Auto · {name}", { name: name(use.model) }) : t("Auto");
  const label = named(modelName);
  // The button shows the model's own name, so the level button beside it stays in sight (4.14); the whole line is its name.
  const short = named(modelShort);
  // The person's Workspace models (1.37.0) follow Arc's: each runs on a base the host serves.
  const baseOf = (m: ModelChoice) => m.base ?? null;
  const local = models.filter((m) => !m.cloud && !baseOf(m));
  const cloud = models.filter((m) => m.cloud && !baseOf(m));
  const workspace = models.filter((m) => baseOf(m));
  const download = (m: ModelChoice) => {
    api()
      // A Workspace model's base is what the Mac lacks.
      .downloadModel(baseOf(m) ?? m.id)
      .then(() => refreshModels())
      .catch((e) => toast(errorText(e)));
  };
  const row = (m: ModelChoice) => {
    // Today's rows: the level over the model that serves it («Arc Heavy» / «Inkling 2 Mini · Q8»).
    const parts = modelParts(m);
    const quant = (m as NamedModel).quant;
    const base = baseOf(m) ? models.find((x) => x.id === baseOf(m)) : null;
    const sub = [
      base ? t("on {name}", { name: modelName(base) }) : parts.level ? parts.model : m.cloud ? m.id : null,
      !m.available ? m.reason || t("not available") : null,
      m.downloading ? (m.downloading.total ? t("downloading {p}%", { p: Math.round((100 * m.downloading.done) / m.downloading.total) }) : t("downloading")) : null,
      // Which level is in memory and which loads when used, as 0.5's Settings › Models said (founder, 2026-12-08).
      fresh && m.available && !m.downloading ? (m.state === "loaded" ? t("in memory") : m.state === "downloaded" ? t("ready, loads when used") : null) : null,
    ].filter((x): x is string => !!x);
    return (
    <DropdownMenu.Item
      key={m.id}
      disabled={!m.available && (m.cloud || !!m.downloading)}
      onSelect={(e) => {
        if (m.available) onChange(m.id);
        else {
          e.preventDefault();
          download(m);
        }
      }}
      className={cx(menuItem, "items-start")}
      title={m.description || undefined}
    >
      <span className="mt-0.5 w-4">{current?.id === m.id && <Check size={14} />}</span>
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-1.5">
          <span className="truncate font-medium" title={quant ? `${m.name} ${quant}` : undefined}>
            {parts.level ?? parts.model}
          </span>
          {m.vision && <Eye size={12} className="text-faint" aria-label={t("sees pictures")} />}
          {m.cloud && <Cloud size={12} className="text-faint" aria-label={t("cloud")} />}
        </span>
        {sub.length > 0 && <span className="block text-[11.5px] text-faint">{sub.join(" · ")}</span>}
      </span>
      {!m.available && !m.cloud && !m.downloading && (
        <span className="mt-0.5 inline-flex shrink-0 items-center gap-1 text-[11.5px] text-accent">
          <Download size={12} />
          {t("Download")}
        </span>
      )}
      {m.downloading && <Loader2 size={13} className="arc-spin mt-0.5 shrink-0 text-faint" />}
    </DropdownMenu.Item>
    );
  };
  return (
    <DropdownMenu.Root open={open} onOpenChange={onOpenChange}>
      <DropdownMenu.Trigger asChild>
        <button type="button" aria-label={t("Model: {name}", { name: label })} title={label} className="inline-flex h-8 min-w-16 max-w-64 items-center gap-1 rounded-lg px-2 text-[12.5px] text-muted hover:bg-panel hover:text-ink">
          <span className="min-w-0 truncate">{short}</span>
          <ChevronDown size={13} className="shrink-0" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content side="top" align="end" sideOffset={6} className={cx(menuContent, "w-72")}>
          <DropdownMenu.Item onSelect={() => onChange(null)} className={cx(menuItem, "items-start")}>
            <span className="mt-0.5 w-4">{value == null && <Check size={14} />}</span>
            <span>
              <span className="font-medium">{t("Auto")}</span>
              <span className="block text-[11.5px] text-faint">{auto ? t("Arc chooses · now {name}", { name: modelName(auto) }) : t("Arc chooses")}</span>
            </span>
          </DropdownMenu.Item>
          {local.length > 0 && <DropdownMenu.Label className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide text-faint uppercase">{t("On this Mac")}</DropdownMenu.Label>}
          {local.map(row)}
          {cloud.length > 0 && <DropdownMenu.Label className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide text-faint uppercase">{t("Cloud")}</DropdownMenu.Label>}
          {cloud.map(row)}
          {workspace.length > 0 && <DropdownMenu.Label className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide text-faint uppercase">{t("Workspace")}</DropdownMenu.Label>}
          {workspace.map(row)}
          <DropdownMenu.Separator className="my-1 h-px bg-line" />
          {/* Other models and their downloads live in Settings › Models (founder, 2026-12-08). */}
          <DropdownMenu.Item onSelect={() => runCommand("settings", "models")} className={menuItem}>
            <span className="w-4" />
            {t("Manage models…")}
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/** What a level does, as 0.5 says it under each (6c, 050-4.14): «Its default» for the level the model's chat holds. */
function levelHint(id: string, isDefault: boolean, top: boolean, t: ReturnType<typeof useT>) {
  if (isDefault) return t("Its default");
  if (top) return `${t("Reasons longest")} · ${t("Much slower")}`;
  return LEVEL_HINT[id] ? t(LEVEL_HINT[id]) : "";
}

/** The engine's table (`GET /earendel/reasoning`): the level a job uses when the person chooses none. */
/**
 * The level beside the model in the composer (6c, rc.1 4.14; 0.5 shows «High» there): the one chosen for the chat;
 * else the person's default; else the level the model's chat holds (0.5.0 chat_default); else Automatic.
 */
function useLevelName(model: ModelChoice, value: string | null, personDefault: string | null) {
  const t = useT();
  const lang = useLang();
  const table = useHostRead("/reasoning", readJobDefaults);
  const picked = model.reasoning.find((l) => l.id === value) ?? model.reasoning.find((l) => l.id === personDefault);
  const chat = table.data?.chat[model.id];
  return picked ? levelName(lang, picked) : chat ? (lang === "it" ? chat.it : chat.en) : t("Automatic|reasoning");
}

/** A picture's chip shows the picture (6c, rc.1 4.2: 0.5 does), from the host as a sent one does; else a clip. */
function ChipIcon({ file }: { file: Pending }) {
  const [failed, setFailed] = useState(false);
  const picture = (file.media ?? pictureType(file.name))?.startsWith("image/");
  if (!picture || !file.id || failed) return <Paperclip size={12} />;
  return <img src={api().contentUrl(file.id)} alt="" onError={() => setFailed(true)} className="-my-0.5 size-5 shrink-0 rounded-sm border border-edge object-cover" />;
}

/** A draft's file carries no type: a picture is known by its name's extension. */
const pictureType = (name: string) => (/\.(png|jpe?g|gif|webp|heic|heif|bmp|tiff?|avif)$/i.test(name) ? "image/" : undefined);

const readJobDefaults = (v: unknown) => ({ job: parseJobDefaults(v), chat: parseChatDefaults(v) });
/** The radio value of «Automatic»: no level sent. */
const AUTO = "__auto__";

/**
 * The reasoning level's own button beside the model (coordinator 2026-12-06, 6c 4.14: 0.5's «High ⌄», one click;
 * Giuseppe: «importantissimo»). It names the level the turn uses (useLevelName) and opens the line on top, then
 * «Automatic» (Recommended: the person's default, else the model's chat level, else the chat adapts per message; a job
 * uses the engine's job_default) and the levels the answering model reads, «Much slower» on the top of a ladder (local
 * models: time, never usage). With nothing chosen the check sits on Automatic and no level is sent; a level picked
 * travels in the turn's body as before. A model with no levels has no button.
 */
function LevelMenu({ use, value, onChange }: { use: TurnModel | null; value: string | null; onChange: (r: string | null) => void }) {
  const personDefault = useStore((x) => x.settings?.reasoning_default ?? null);
  // The model whose levels the button offers: the one the turn answers with.
  const model = use?.kind === "chosen" || use?.kind === "default" ? (use.model ?? undefined) : undefined;
  if (!model || !model.reasoning.length) return null;
  return <Levels model={model} value={sentReasoning(use, value)} personDefault={sentReasoning(use, personDefault)} onChange={onChange} />;
}

function Levels({ model, value, personDefault, onChange }: { model: ModelChoice; value: string | null; personDefault: string | null; onChange: (r: string | null) => void }) {
  const t = useT();
  const lang = useLang();
  const table = useHostRead("/reasoning", readJobDefaults);
  const name = useLevelName(model, value, personDefault);
  const levels = model.reasoning;
  const jobLevel = table.data?.job[model.id];
  // 0.5.0: some models' chat holds a level of its own instead of adapting (thinking.rs chat_default).
  const chatLevel = table.data?.chat[model.id];
  const named = (l: { en: string; it: string }) => (lang === "it" ? l.it : l.en);
  const own = levels.find((l) => l.id === personDefault);
  const checked = levels.some((l) => l.id === value) ? value! : AUTO;
  const autoHint = own
    ? t("Uses your default: {level}", { level: levelName(lang, own) })
    : chatLevel
      ? !jobLevel
        ? t("Uses {level} in chat", { level: named(chatLevel) })
        : jobLevel.id === chatLevel.id
          ? t("Uses {level} in chat and in jobs", { level: named(chatLevel) })
          : t("Uses {chat} in chat and {job} in jobs", { chat: named(chatLevel), job: named(jobLevel) })
      : jobLevel
        ? t("In chat it adapts to each message; jobs use {level}", { level: named(jobLevel) })
        : t("In chat it adapts to each message");
  // The top of a ladder of three or more is the slow one (Inkling's Max, Qwen3.8's Extra high); on/off has none.
  const slow = levels.length >= 3 ? levels[levels.length - 1]!.id : null;
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button type="button" aria-label={t("Reasoning: {level}", { level: name })} title={t("Reasoning")} className="inline-flex h-8 min-w-0 max-w-32 items-center gap-1 rounded-lg px-2 text-[12.5px] text-muted hover:bg-panel hover:text-ink">
          <span className="min-w-0 truncate">{name}</span>
          <ChevronDown size={13} className="shrink-0" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content side="top" align="end" sideOffset={6} className={cx(menuContent, "w-64")}>
          <div className="px-2 pt-1 pb-1.5 text-[11.5px] leading-snug text-faint">{t("More reasoning: more thorough answers, but slower")}</div>
          <DropdownMenu.RadioGroup value={checked} onValueChange={(id) => onChange(id === AUTO ? null : id)}>
            <DropdownMenu.RadioItem value={AUTO} aria-label={t("Automatic|reasoning")} className={cx(menuItem, "items-start")}>
              <span className="mt-0.5 w-4">
                <DropdownMenu.ItemIndicator>
                  <Check size={14} />
                </DropdownMenu.ItemIndicator>
              </span>
              <span className="min-w-0 flex-1">
                <span className="flex items-center gap-1.5">
                  {t("Automatic|reasoning")}
                  <span className="rounded-full bg-accent-soft px-1.5 text-[10.5px] font-medium text-accent">{t("Recommended")}</span>
                </span>
                <span className="block text-[11.5px] text-faint">{autoHint}</span>
              </span>
            </DropdownMenu.RadioItem>
            {levels.map((l) => (
              <DropdownMenu.RadioItem key={l.id} value={l.id} aria-label={levelName(lang, l)} className={cx(menuItem, "items-start")}>
                <span className="mt-0.5 w-4">
                  <DropdownMenu.ItemIndicator>
                    <Check size={14} />
                  </DropdownMenu.ItemIndicator>
                </span>
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-1.5">{levelName(lang, l)}</span>
                  <span className="block text-[11.5px] text-faint">{levelHint(l.id, l.id === chatLevel?.id, l.id === slow, t)}</span>
                </span>
              </DropdownMenu.RadioItem>
            ))}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/** The `@` picker: files of the chat's project folder (its last job's), filtered as the person types. */
function FilePicker({ conversationId, query, keysRef, onPick, onClose }: {
  conversationId: string;
  query: string;
  /** The composer's textarea hands its keys here first while the picker is open. */
  keysRef: React.RefObject<((e: React.KeyboardEvent) => boolean) | null>;
  onPick: (path: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [state, setState] = useState<{ q: string; files: string[]; truncated: boolean; noProject: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      api()
        .projectFiles(conversationId, query, 50)
        .then((r) => {
          if (!live) return;
          setState({ q: query, files: r.files, truncated: r.truncated, noProject: !r.project_dir });
          setError(null);
          setActive(0);
        })
        .catch((e) => {
          if (!live) return;
          // 404: the folder cannot be read (or a host before 1.5.0); 503: this host does not list files.
          setError(e instanceof ApiError && (e.status === 404 || e.status === 503) ? t("The project's files cannot be listed here.") : errorText(e));
        });
    }, 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [conversationId, query, t]);
  const files = state?.files ?? [];
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
      return true;
    }
    if (!files.length) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => (a + (e.key === "ArrowDown" ? 1 : files.length - 1)) % files.length);
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      onPick(files[Math.min(active, files.length - 1)]!);
      return true;
    }
    return false;
  };
  useEffect(() => {
    keysRef.current = onKey;
  });
  useEffect(() => () => void (keysRef.current = null), [keysRef]);
  return (
    <div role="listbox" aria-label={t("Project files")} className="mx-2 mt-2 max-h-56 overflow-y-auto rounded-lg border border-line bg-bg p-1 text-[12.5px]">
      {error ? (
        <div className="px-2 py-1.5 text-muted">{error}</div>
      ) : !state ? (
        <div className="px-2 py-1.5 text-faint">{t("Looking…")}</div>
      ) : state.noProject ? (
        <div className="px-2 py-1.5 text-faint">{t("No project files yet: they appear after the chat's first project job.")}</div>
      ) : files.length === 0 && !state.q ? (
        <div className="px-2 py-1.5 text-faint">{t("This chat's project has no files yet.")}</div>
      ) : files.length === 0 ? (
        <div className="px-2 py-1.5 text-faint">{t("No file matches “{q}”.", { q: state.q })}</div>
      ) : (
        <>
          {files.map((f, i) => (
            <button
              key={f}
              type="button"
              role="option"
              aria-selected={i === active}
              onMouseDown={(e) => e.preventDefault()}
              onMouseEnter={() => setActive(i)}
              onClick={() => onPick(f)}
              className={cx("flex w-full items-center gap-2 rounded-md px-2 py-1 text-left font-mono text-[12px]", i === active ? "bg-panel text-ink" : "text-muted")}
            >
              <FileCode2 size={12} className="shrink-0 text-faint" />
              <span className="truncate">{f}</span>
            </button>
          ))}
          {state.truncated && <div className="px-2 py-1 text-[11.5px] text-faint">{t("More files match: type more of the name.")}</div>}
        </>
      )}
    </div>
  );
}

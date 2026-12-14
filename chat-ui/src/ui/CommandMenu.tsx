import { useEffect, useState, type ReactNode } from "react";
import { Box, Cpu, Database, FileText, Folder, Gauge, Globe, MessageCircleDashed, SlidersHorizontal, Split, TvMinimalPlay } from "lucide-react";
import { useStore } from "@/state/store";
import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { matchingCommands, matchingPrompts, type CommandScope, type PromptItem, type SkillItem, type SlashCommand, type Trigger } from "@/state/commands";
import { loadPrompts, usePrompts } from "@/state/prompts";
import { cancelSkills, loadSkills, useSkills } from "@/state/skills";
import { cancelKnowledge, isYoutubeUrl, loadKnowledge, useKnowledge } from "@/state/knowledge";

// Today's suggestion list for «/» (CommandSuggestionList.svelte, Commands/SlashCommands.svelte): under
// «Commands», Temporary on a new chat (with the switch's state beside it), Fork and Status on a chat with messages, then Model and Settings; ↑↓ move, Enter or Tab picks,
// Escape closes. Fork is greyed out while an answer runs, and picking it then does nothing (today's
// forkDisabled). Then, under «Prompts», the person's prompts whose command contains the letters, by name: the
// command, then the name. Then, on a host that has them (1.37.0), under «Skills» the Open WebUI skills the host
// finds for the letters, each as its name and then its id; «$» lists those alone (Commands/Skills.svelte). The
// list shows only while something matches, so a «/» that matches nothing is plain text.
// «#» (Commands/Knowledge.svelte), on a host whose turn reads knowledge references (1.48.0): a typed address that starts
// with «http» first, as a web page (a YouTube one as a video), then under «Collections» the knowledge bases and
// under «Files» their files that the host finds for the letters, each file's tooltip its knowledge base's name. From
// 1.49.0, before them under «Folders», the chat folders whose name has the letters (today's getFolderItems).

export type CommandPick =
  | { type: "command"; id: SlashCommand }
  | { type: "prompt"; prompt: PromptItem }
  | { type: "skill"; skill: SkillItem }
  /** A knowledge base, one of its files, or (1.49.0) a chat folder: sent as the import's `{kind, id, name}`. */
  | { type: "knowledge"; item: { kind: string; id: string; name: string } }
  | { type: "web"; url: string };

const pickKey = (p: CommandPick) =>
  p.type === "command"
    ? p.id
    : p.type === "prompt"
      ? `prompt:${p.prompt.command}`
      : p.type === "skill"
        ? `skill:${p.skill.id}`
        : p.type === "knowledge"
          ? `${p.item.kind}:${p.item.id}`
          : `web:${p.url}`;

type Row = { pick: CommandPick; icon: ReactNode; label: string; hint: string; tip: string; group: string; disabled?: boolean };

// Today's rows: their name, the short text beside it and the tooltip (SlashCommands.svelte 271-434).
const ROWS: Record<SlashCommand, (t: (s: string) => string, temporaryOn: boolean) => { icon: ReactNode; label: string; hint: string; tip: string }> = {
  temporary: (t, on) => ({ icon: <MessageCircleDashed size={13} />, label: t("Temporary"), hint: on ? t("On") : t("Off"), tip: t("Toggle temporary chat for this new chat.") }),
  fork: (t) => ({ icon: <Split size={13} />, label: t("Fork"), hint: t("Current branch"), tip: t("Fork the current chat branch into a new chat.") }),
  status: (t) => ({ icon: <Gauge size={13} />, label: t("Status"), hint: t("Check what is running in this chat."), tip: t("Check what is running in this chat.") }),
  model: (t) => ({ icon: <Cpu size={13} />, label: t("Model"), hint: "/model", tip: t("Show or switch the current model.") }),
  settings: (t) => ({ icon: <SlidersHorizontal size={13} />, label: t("Settings"), hint: "/settings", tip: t("Open settings.") }),
};

export function CommandMenu({
  trigger,
  scope,
  forkDisabled = false,
  temporaryOn = false,
  skills: withSkills = false,
  knowledge: withKnowledge = false,
  folders: withFolders = false,
  keysRef,
  onPick,
  onClose,
}: {
  trigger: Trigger;
  scope?: CommandScope;
  forkDisabled?: boolean;
  /** The new chat's temporary switch, shown beside Temporary. */
  temporaryOn?: boolean;
  /** The host lists skills and takes them on a send (1.37.0). */
  skills?: boolean;
  /** The host lists knowledge and takes it as a reference on a send (1.40.0). */
  knowledge?: boolean;
  /** The host reads a «#» chat folder (1.49.0). */
  folders?: boolean;
  keysRef: React.RefObject<((e: React.KeyboardEvent) => boolean) | null>;
  onPick: (p: CommandPick) => void;
  onClose: () => void;
}) {
  const t = useT();
  // The highlighted row, back to the first whenever the typed word changes (today's selectedIdx = 0 on query).
  const word = trigger.char + trigger.q;
  const [hl, setHl] = useState({ word, i: 0 });
  const active = hl.word === word ? hl.i : 0;
  const setActive = (f: number | ((a: number) => number)) => setHl({ word, i: typeof f === "function" ? f(active) : f });
  const slash = trigger.char === "/";
  const prompts = usePrompts((s) => s.prompts);
  const skills = useSkills((s) => s.skills);
  useEffect(() => {
    if (slash) loadPrompts();
  }, [slash]);
  const askSkills = withSkills && (slash || trigger.char === "$");
  useEffect(() => {
    if (!askSkills) return;
    loadSkills(trigger.q);
    return cancelSkills;
  }, [askSkills, trigger.q]);
  const skillRows = askSkills
    ? skills.map((k): Row => ({ pick: { type: "skill", skill: k }, group: t("Skills"), icon: <Box size={13} />, label: k.name, hint: k.id, tip: k.description ? `${k.name}: ${k.description}` : k.name }))
    : [];
  const hash = withKnowledge && trigger.char === "#";
  const knowledge = useKnowledge((s) => s.items);
  const allFolders = useStore((s) => s.app.folders);
  const folderRows: Row[] =
    hash && withFolders
      ? Object.values(allFolders)
          .filter((f) => f.name.toLowerCase().includes(trigger.q.toLowerCase()))
          .map((f) => ({ pick: { type: "knowledge", item: { kind: "folder", id: f.id, name: f.name } }, group: t("Folders"), icon: <Folder size={13} />, label: f.name, hint: "", tip: t("Folder") }))
      : [];
  useEffect(() => {
    if (hash) loadKnowledge(trigger.q);
  }, [hash, trigger.q]);
  useEffect(() => (hash ? cancelKnowledge : undefined), [hash]);
  const youtube = isYoutubeUrl(trigger.q);
  const webRow: Row = { pick: { type: "web", url: trigger.q }, group: "", icon: youtube ? <TvMinimalPlay size={13} /> : <Globe size={13} />, label: trigger.q, hint: "", tip: youtube ? t("YouTube") : t("Web") };
  const knowledgeRows: Row[] = hash
    ? [
        ...(trigger.q.startsWith("http") ? [webRow] : []),
        ...folderRows,
        ...knowledge.map(
          (k): Row =>
            k.kind === "collection"
              ? { pick: { type: "knowledge", item: k }, group: t("Collections"), icon: <Database size={13} />, label: k.name, hint: "", tip: t("Collection") }
              : { pick: { type: "knowledge", item: k }, group: t("Files"), icon: <FileText size={13} />, label: k.name, hint: "", tip: `${k.description ?? ""} > ${t("File")}` },
        ),
      ]
    : [];
  const rows: Row[] = slash
    ? [
        ...matchingCommands(trigger.q, scope).map((id): Row => ({ pick: { type: "command", id }, group: t("Commands"), disabled: id === "fork" && forkDisabled, ...ROWS[id](t, temporaryOn) })),
        ...matchingPrompts(prompts, trigger.q).map((p): Row => ({ pick: { type: "prompt", prompt: p }, group: t("Prompts"), icon: null, label: p.command, hint: p.name, tip: p.name })),
        ...skillRows,
      ]
    : trigger.char === "$"
      ? skillRows
      : knowledgeRows;
  const onKey = (e: React.KeyboardEvent) => {
    if (!rows.length) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => (a + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
      return true;
    }
    if ((e.key === "Enter" || e.key === "Tab") && !e.nativeEvent.isComposing) {
      e.preventDefault();
      const row = rows[Math.min(active, rows.length - 1)]!;
      if (!row.disabled) onPick(row.pick);
      return true;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
      return true;
    }
    return false;
  };
  useEffect(() => {
    keysRef.current = onKey;
  });
  useEffect(() => () => void (keysRef.current = null), [keysRef]);
  if (!rows.length) return null;
  return (
    <div role="listbox" aria-label={trigger.char === "$" ? t("Skills") : trigger.char === "#" ? t("Knowledge") : t("Commands")} className="mx-2 mt-2 max-h-60 overflow-y-auto rounded-lg border border-line bg-bg p-1 text-[12.5px]">
      {rows.map((r, i) => (
        <div key={pickKey(r.pick)}>
          {r.group && (i === 0 || rows[i - 1]!.group !== r.group) && <div className="px-2 pt-1 pb-0.5 text-[11px] text-faint">{r.group}</div>}
          <button
            type="button"
            role="option"
            aria-selected={i === active}
            aria-disabled={r.disabled || undefined}
            title={r.tip}
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => setActive(i)}
            onClick={() => !r.disabled && onPick(r.pick)}
            className={cx("flex w-full items-center gap-2 rounded-md px-2 py-1 text-left", i === active ? "bg-panel text-ink" : "text-muted", r.disabled && "opacity-50")}
          >
            <span className="flex w-4 shrink-0 justify-center text-faint">{r.icon}</span>
            <span className="truncate">{r.label}</span>
            <span className="ml-auto shrink-0 text-[11px] text-faint">{r.hint}</span>
          </button>
        </div>
      ))}
    </div>
  );
}

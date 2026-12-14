import { useT } from "@/i18n/i18n";
import { runCommand } from "@/frame/shell";
import { Button, List, Section } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { backToChat } from "../route";

/** The seven sections of the native help (HelpWindow.swift), worded for this window, plus «Your work». */
export const HELP_SECTIONS: { title: string; text: string }[] = [
  {
    title: "What Earendel does",
    text: "Earendel is a local agent harness. Arc, its assistant, works on your Mac with open models run locally by Earendel’s built-in engine. Chats, projects and files stay on the Mac.",
  },
  {
    title: "Getting started",
    text: "New chat opens a conversation. Write what you need: Arc answers, or starts a job on a project when the request calls for it.",
  },
  {
    title: "Working on a project",
    text: "Choose a folder with Project, beside the text field: the chat’s project work happens there, with its build and tests. A message sent while a job runs goes to that job as a correction.",
  },
  {
    title: "Seeing what Arc does",
    text: "Arc’s activity tells the jobs step by step, with the exact command on request. Agents shows Arc’s subagents at work. Stop interrupts an answer or a job; on the Agents page it asks first.",
  },
  {
    title: "Files and terminal",
    text: "The side panel (⌥⌘B) keeps one tab per section: Changes, Browser, Files, Terminal and Background activity (⌥⌘1…⌥⌘5, or from “+”). Show the terminal (⌃⌘T) opens or closes the terminals at the bottom; they close when you quit Earendel.",
  },
  {
    title: "Your work",
    text: "Artifacts gathers the files Arc made, with a preview. Routines repeats a request on a schedule. Memory keeps what Arc should know about you, and you choose what stays.",
  },
  {
    title: "Chats",
    text: "Open a chat’s menu in the sidebar to rename, pin, move, export, archive or delete it. Delete always asks for confirmation.",
  },
  {
    title: "Settings",
    text: "The shortcuts in this help are the defaults. Settings (⌘,) gathers models, appearance, shortcuts, security and voice. Search a setting with ⌘F. Shortcuts are changed in Settings › Shortcuts.",
  },
];

/** Shortcuts this window defines; a session that adds one adds its row here. */
export const SHORTCUTS: { keys: string; action: string }[] = [
  { keys: "⇧⌘O", action: "New chat" },
  { keys: "⌘K", action: "Search chats" },
  { keys: "⌘,", action: "Settings" },
  { keys: "⌘?", action: "Help" },
  { keys: "Esc", action: "Back to the chat, from a page" },
  { keys: "Enter", action: "Send" },
  { keys: "⇧Enter", action: "New line" },
  { keys: "Esc", action: "Stop, when the text field is empty" },
];

export function HelpPage() {
  const t = useT();
  return (
    <PageFrame onBack={backToChat} title={t("Earendel Help")}>
      {HELP_SECTIONS.map((s) => (
        <Section key={s.title} title={t(s.title)}>
          <p className="text-[13.5px] leading-relaxed text-muted">{t(s.text)}</p>
        </Section>
      ))}
      <Section
        title={t("Keyboard shortcuts")}
        action={
          <Button variant="quiet" onClick={() => runCommand("settings", "shortcuts")}>
            {t("Change shortcuts in Settings")}
          </Button>
        }
      >
        <List label={t("Keyboard shortcuts")}>
          {SHORTCUTS.map((s) => (
            <li key={s.action} className="flex items-center justify-between px-4 py-2 text-[13px]">
              <span>{t(s.action)}</span>
              <kbd className="rounded-md border border-edge bg-panel px-1.5 py-0.5 font-sans text-[12px] text-muted">{s.keys}</kbd>
            </li>
          ))}
        </List>
      </Section>
    </PageFrame>
  );
}

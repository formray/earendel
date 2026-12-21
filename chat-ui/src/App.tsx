import { useEffect, useState } from "react";
import { Tooltip } from "radix-ui";
import { RefreshCw } from "lucide-react";
import { Frame, FrameContext } from "@/frame/Frame";
import { ServiceBanner } from "@/frame/ServiceBanner";
import { StatusBar } from "@/frame/StatusBar";
import { onCommand, runCommand } from "@/frame/shell";
import { Toast } from "@/frame/Toast";
import { useT } from "@/i18n/i18n";
import { Button, Collapse, Spinner } from "@/kit";
import { PageView } from "@/pages/PageView";
import { chatOnRoute, openPage, openPageCommand, tabsOnRoute, usePage } from "@/pages/route";
import { navigate, useRoute } from "@/state/route";
import { newChatHere } from "@/state/projects";
import { getTabs, reconcileTabs, setTabs, tabCommands, useTabs } from "@/state/tabs";
import { adoptTemporary, endAllOnLeave, endUnshown, isTemporaryId, pruneGoneTemporaries, setTemporary, temporaryGone, useTemporary } from "@/state/temporary";
import { boot, openConversation, saveSettings, useStore } from "@/state/store";
import { useKeepAwake } from "@/state/keepAwake";
import { setViewMode } from "@/state/viewMode";
import { ConversationView } from "@/ui/ConversationView";
import { SearchDialog } from "@/ui/SearchDialog";
import { OnboardingGate } from "@/settings/OnboardingGate";
import { SettingsWindow, targetOf, type SettingsTarget } from "@/settings/SettingsWindow";
import { useAutoArchive } from "@/settings/sessions";
import { useLook } from "@/settings/useLook";
import { pref, setPref, usePref, usePrefs } from "@/settings/prefs";
import { Sidebar } from "@/ui/Sidebar";
import { useLaneChats } from "@/ui/ProjectLanes";
import { WorktreeDialog } from "@/workspace/git/WorktreeDialog";
import { BottomTerminal } from "@/workspace/BottomTerminal";
import { WorkspacePanel } from "@/workspace/WorkspacePanel";

function useTheme() {
  useLook();
  useAutoArchive();
  const lang = useStore((s) => s.settings?.language);
  useEffect(() => {
    document.documentElement.lang = lang === "it" ? "it" : "en";
  }, [lang]);
}

export function App() {
  const t = useT();
  const bootState = useStore((s) => s.boot);
  const bootError = useStore((s) => s.bootError);
  const route = useRoute();
  const page = usePage();
  // The chat list shown or hidden: the page key Settings › Layout also sets (EarendelSessionsHidden).
  const sidebar = !usePref("EarendelSessionsHidden");
  const setSidebar = (shown: boolean | ((was: boolean) => boolean)) => setPref("EarendelSessionsHidden", !(typeof shown === "function" ? shown(!pref("EarendelSessionsHidden")) : shown));
  const [search, setSearch] = useState(false);
  const [settings, setSettings] = useState<SettingsTarget | null>(null);
  const title = useStore((s) => s.conv?.conversation.title);
  useTheme();
  useKeepAwake();
  // A worktree lane opened from the dialog opens a new chat working in it.
  useLaneChats();

  useEffect(() => {
    void boot();
  }, []);
  useEffect(() => {
    if (bootState !== "ready") return;
    const { activeId, conv } = useStore.getState();
    const chat = chatOnRoute(route, page, { activeId, loaded: conv !== null });
    if (chat !== "keep") void openConversation(chat);
  }, [route, page, bootState]);
  // The chat on screen is the current tab's (or the tab that already shows it); a page leaves the tabs alone.
  useEffect(() => setTabs(tabsOnRoute(getTabs(), route, page)), [route, page]);
  // A chat deleted here or elsewhere leaves its tabs; a tab carried over from today's app shows the chat it was
  // imported as. Again when the tabs change, since the host's choices can arrive after the lists.
  const known = useStore((s) => s.app.conversations);
  const tabs = useTabs();
  const live = useTemporary((s) => s.live);
  useEffect(() => {
    if (bootState !== "ready") return;
    reconcileTabs(known, route, live);
  }, [known, bootState, route, tabs, live]);
  // Temporary chats (1.39.0): opening a saved chat turns the new chat's switch off (today's loadChat); the one on
  // screen is this page's, also after a reload; one that no tab shows any more ends, and so do all when the page
  // goes. One the host no longer has (it restarted, or this page ended it before a reload) gives a new chat.
  const convError = useStore((s) => s.convError);
  const tempTitle = useStore((s) => (isTemporaryId(route) && s.conv?.conversation.id === route ? s.conv.conversation.title : undefined));
  useEffect(() => {
    if (route && !isTemporaryId(route)) setTemporary(false);
    if (isTemporaryId(route)) adoptTemporary(route, tempTitle);
  }, [route, tempTitle]);
  useEffect(() => {
    if (bootState === "ready") endUnshown([...tabs.ids, route]);
  }, [tabs, route, bootState]);
  const prefsHost = usePrefs((s) => s.host);
  useEffect(() => {
    if (bootState === "ready" && prefsHost === "ready") void pruneGoneTemporaries();
  }, [bootState, prefsHost]);
  useEffect(() => {
    if (convError === "not_found" && isTemporaryId(route)) temporaryGone(route);
  }, [convError, route]);
  useEffect(() => {
    window.addEventListener("pagehide", endAllOnLeave);
    return () => window.removeEventListener("pagehide", endAllOnLeave);
  }, []);
  useEffect(() => {
    document.title = route && title ? `${title} — Earendel` : "Earendel";
  }, [route, title]);

  // What the frame's commands do (the shell's menus, the page's keys and buttons go through them).
  useEffect(() => {
    const off = [
      onCommand("new-chat", newChatHere),
      onCommand("search", () => setSearch(true)),
      onCommand("settings", (arg) => setSettings(targetOf(arg))),
      onCommand("open-conversation", (arg) => {
        if (arg) navigate(arg);
      }),
      onCommand("new-tab", tabCommands.newTab),
      onCommand("close-tab", tabCommands.closeTab),
      onCommand("next-tab", tabCommands.nextTab),
      onCommand("previous-tab", tabCommands.previousTab),
      onCommand("toggle-sidebar", () => setSidebar((v) => !v)),
      onCommand("appearance", (arg) => {
        if (arg === "system" || arg === "light" || arg === "dark") void saveSettings({ appearance: arg });
      }),
      onCommand("simple-view", () => setViewMode("simple")),
      onCommand("advanced-view", () => setViewMode("advanced")),
      onCommand("open-page", openPageCommand),
      onCommand("help", () => openPage("help")),
      onCommand("stop", () => {
        const { activeId, api } = useStore.getState();
        if (activeId && api) void api.stop(activeId);
      }),
    ];
    return () => off.forEach((f) => f());
  }, []);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      // Next/previous tab: ⌃Tab, ⌃⇧Tab, ⌘⇧] and ⌘⇧[ (what Safari and the shell use).
      if ((e.ctrlKey && e.key === "Tab") || (e.metaKey && e.shiftKey && (e.key === "]" || e.key === "}" || e.key === "[" || e.key === "{"))) {
        e.preventDefault();
        runCommand(e.key === "Tab" ? (e.shiftKey ? "previous-tab" : "next-tab") : e.key === "]" || e.key === "}" ? "next-tab" : "previous-tab");
        return;
      }
      const mod = e.metaKey || e.ctrlKey;
      if (!mod) return;
      if (e.key.toLowerCase() === "k" && !e.shiftKey) {
        e.preventDefault();
        runCommand("search");
      } else if (e.key.toLowerCase() === "o" && e.shiftKey) {
        e.preventDefault();
        runCommand("new-chat");
      } else if (e.key === ",") {
        e.preventDefault();
        runCommand("settings");
      } else if (e.key === "?" || e.key === "/") {
        // ⌘? (⌘⇧/ on most layouts): Help, as in the native app's Help menu.
        e.preventDefault();
        runCommand("help");
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  if (bootState !== "ready") {
    return (
      <div className="flex h-full items-center justify-center">
        {bootState === "starting" ? (
          <div className="flex items-center gap-2 text-muted">
            <Spinner />
            {t("Connecting to Earendel…")}
          </div>
        ) : (
          <div className="max-w-md text-center">
            <p className="text-[14px] font-medium">{t("The chat cannot reach Earendel.")}</p>
            <p className="mt-1 text-[12.5px] text-muted">{bootError}</p>
            <Button className="mt-3" onClick={() => { useStore.setState({ boot: "starting" }); void boot(); }}>
              <RefreshCw size={14} />
              {t("Try again")}
            </Button>
          </div>
        )}
        <ServiceBanner />
      </div>
    );
  }

  return (
    <Tooltip.Provider>
      <FrameContext value={{ sidebar, onShowSidebar: () => setSidebar(true), onToggleSidebar: () => setSidebar((v) => !v) }}>
        <Frame
          sidebar={
            <Collapse open={sidebar} keep>
              <Sidebar onSearch={() => setSearch(true)} onSettings={(p) => setSettings(targetOf(p))} onHide={() => setSidebar(false)} />
            </Collapse>
          }
          main={page ? <PageView name={page} /> : <ConversationView id={route} />}
          panel={<WorkspacePanel away={!!page} />}
          bottom={!page && <BottomTerminal />}
          status={<StatusBar activityInChat={!page} />}
        />
      </FrameContext>
      {search && <SearchDialog onClose={() => setSearch(false)} />}
      {settings && <SettingsWindow key={JSON.stringify(settings)} target={settings} onClose={() => setSettings(null)} />}
      <OnboardingGate />
      <ServiceBanner />
      {/* The one «New worktree» dialog: the sidebar, the project menu and the composer's branch row open it. */}
      <WorktreeDialog />
      <Toast />
    </Tooltip.Provider>
  );
}

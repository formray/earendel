import { assignmentName } from "@/state/delegation";
import { useProposalOpener } from "@/state/idleComposer";
import { DropdownMenu } from "radix-ui";
import { Check, CircleArrowOutUpRight, Cloud, Laptop } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { cx, MenuItem, MenuLabel, MenuSeparator, menuContent, menuItem } from "@/kit";
import { choose, useShownChoice } from "@/state/choice";
import { useHostStatus } from "@/state/hostStatus";
import { useRoute } from "@/state/route";
import { useStore } from "@/state/store";
import { parseCloud } from "./cloud";
import { chipHelp, chipText, chosenCloud, cloudMenu } from "./cloudStatus";
import { openLink } from "./shell";

/**
 * The status bar's cloud chip (WorkspaceViews.swift `renderCloud`, `showCloudMenu`): where the shown chat's
 * messages go and, for a cloud model, today's budget or the ChatGPT plan; «Data leaving the Mac» while a
 * request is out. Its menu chooses the chat's model through the composer's own writer (`choose`), so a new
 * chat's choice is the draft it will be created with. It offers only the cloud models the chat's own list
 * (v1 `GET /models`) has: the host refuses any other in a chat (S2 1.15.4).
 */
export function CloudChip() {
  const t = useT();
  const lang = useLang();
  const route = useRoute();
  const shown = useStore((s) => (route ? (s.conv?.conversation.id === route ? s.conv.conversation : s.app.conversations[route]) : undefined));
  const choice = useShownChoice();
  const usable = useStore((st) => st.models?.models);
  const s = parseCloud(useHostStatus((st) => st.status?.cloud));
  const chosen = chosenCloud(s, choice.model);
  const assignment = useProposalOpener(({ target, feed }) => {
    if (!feed || feed.conversation !== route || target?.id !== route || target?.project !== feed.project) return;
    return feed.rows.find(r => r.conversation_id === route && r.status === "running" && r.agent !== "codex-local");
  });
  const external = assignment && !s?.active ? assignmentName(assignment.agent, assignment.model) : null;
  const text = external ? t("Cloud delegation") + " · " + external : chipText(s, chosen, lang);
  if (!s || !text) return null;
  const help = external ? t("The agent is working in the cloud. Choosing a chat model does not change this task.") : chipHelp(s, chosen, lang);
  const leaving = s.active > 0 || !!external;
  const Icon = leaving ? CircleArrowOutUpRight : chosen ? Cloud : Laptop;
  const usage = chosen?.plan ? s.chatgpt?.usageUrl : undefined;
  const choosable = s.enabled && s.models.length > 0;
  const offered = { ...s, models: s.models.filter((m) => usable?.some((u) => u.id === m.name && u.cloud && u.available)) };
  const pick = (name: string) => choose(shown ?? null, { model: name || null, reasoning: null });
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger
        aria-label={`${text}. ${help}`}
        className={cx("focus-ring inline-flex h-6 max-w-[360px] items-center gap-1.5 rounded-full px-2 text-[12px] hover:bg-panel", leaving ? "text-warn" : chosen ? "text-accent" : "text-muted")}
      >
        <Icon size={13} aria-hidden />
        <span className="truncate tabular-nums">{text}</span>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content side="top" align="end" sideOffset={6} aria-label={t("Model choice")} className={cx(menuContent, "w-[360px]")}>
          <p className="px-2 pt-1.5 pb-2 text-[12px] text-muted">{help}</p>
          {choosable && (
            <>
              <MenuSeparator />
              <DropdownMenu.RadioGroup value={chosen?.name ?? ""} onValueChange={pick}>
                {cloudMenu(offered, lang).map((item) =>
                  item.header ? (
                    <MenuLabel key={item.title}>{item.title}</MenuLabel>
                  ) : (
                    <DropdownMenu.RadioItem key={item.name ?? ""} value={item.name ?? ""} className={cx(menuItem, "items-start")}>
                      <span className="mt-0.5 w-4 shrink-0">
                        <DropdownMenu.ItemIndicator>
                          <Check size={14} />
                        </DropdownMenu.ItemIndicator>
                      </span>
                      <span>{item.title}</span>
                    </DropdownMenu.RadioItem>
                  ),
                )}
              </DropdownMenu.RadioGroup>
              {offered.models.length === 0 && <p className="px-2 pt-1 pb-1.5 text-[12px] text-faint">{t("Cloud models cannot be chosen in this chat yet.")}</p>}
            </>
          )}
          {usage && (
            <>
              <MenuSeparator />
              <MenuItem onSelect={() => openLink(usage)}>{t("Manage ChatGPT usage…")}</MenuItem>
            </>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

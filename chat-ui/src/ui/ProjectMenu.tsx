import { useState } from "react";
import { DropdownMenu } from "radix-ui";
import { Check, ChevronDown, FolderGit2, Loader2 } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { windowId } from "@/state/windowId";
import { api } from "@/state/store";
import { projectLabel, useHostProjects, useRenamed } from "@/state/projects";
import { cx, menuContent, menuItem, Tip } from "@/kit";

/** A local project the chat can work on: `id` is its folder under Projects/ (`chat/site-1a2b3c`). */
export type ProjectChoice = { id: string; name: string };


/**
 * The projects the composer offers, as today's composer lists them (`composer.js` `showProjectMenu` through
 * `loadProjectRows(choicesOnly:)`): the host's `/earendel/projects/choices` with this window's id.
 */
export async function projectChoices(): Promise<ProjectChoice[]> {
  const r = await api().host().request<{ projects?: { project_id?: unknown; name?: unknown }[] }>("GET", "/projects/choices", undefined, { "X-Earendel-Window": windowId() });
  return (r.projects ?? []).flatMap((p) => (typeof p.project_id === "string" && p.project_id ? [{ id: p.project_id, name: typeof p.name === "string" && p.name ? p.name : p.project_id }] : []));
}

type List = { state: "loading" } | { state: "failed" } | { state: "ready"; projects: ProjectChoice[] };

/**
 * The chat's project (today's «Auto · Project» menu): Auto lets Arc choose; a project from the list makes the
 * chat's project work happen in that folder (`Conversation.project`, read by the host's runner). The list is
 * read each time the menu opens.
 */
export function ProjectMenu({ project, onChange, fixed = false }: { project: string | null; onChange: (p: string | null) => void; fixed?: boolean }) {
  const t = useT();
  const [list, setList] = useState<List>({ state: "loading" });
  const load = () => {
    setList({ state: "loading" });
    projectChoices().then(
      (projects) => setList({ state: "ready", projects }),
      () => setList({ state: "failed" }),
    );
  };
  const renamed = useRenamed();
  const hostNames = useHostProjects((s) => s.names);
  // The names the sidebar shows (a rename, the host's name, a chat folder made readable), never the folder's slug.
  const listed = list.state === "ready" ? Object.fromEntries(list.projects.filter((p) => p.name !== p.id && p.name !== p.id.split("/").pop()).map((p) => [p.id, p.name])) : {};
  const label = (id: string) => projectLabel(id, renamed, { ...hostNames, ...listed });
  const projects = list.state === "ready" ? list.projects.map((p) => ({ ...p, name: label(p.id) })) : [];
  const shown = project ? label(project) : null;
  const extra = project && list.state === "ready" && !projects.some((p) => p.id === project) ? [{ id: project, name: label(project) }] : [];
  const row = (p: ProjectChoice) => (
    <DropdownMenu.Item key={p.id} onSelect={() => onChange(p.id)} className={menuItem}>
      <span className="w-4 shrink-0">{project === p.id && <Check size={14} />}</span>
      <span className="truncate">{p.name}</span>
    </DropdownMenu.Item>
  );
  // As Hermes: an existing chat's composer does not change its project; the sidebar moves it (drag, «Move to
  // project»). The chip only names it.
  if (fixed)
    return (
      <Tip text={shown ? t("This chat works on the project “{name}”. To move it, drag it onto another project in the sidebar or use its «Move to project».", { name: shown }) : t("Arc chooses this chat's project. To put it in a project, drag it onto one in the sidebar or use its «Move to project».")}>
        <span aria-label={shown ? t("Project: {name}", { name: shown }) : t("Project: Auto")} className={cx("inline-flex h-8 min-w-8 max-w-48 shrink-[4] items-center gap-1.5 rounded-lg px-2 text-[12.5px]", shown ? "bg-accent-soft text-accent" : "text-muted")}>
          <FolderGit2 size={15} className="shrink-0" />
          <span className="truncate">{shown ?? t("Auto · Project")}</span>
        </span>
      </Tip>
    );
  return (
    <DropdownMenu.Root onOpenChange={(o) => o && load()}>
      <Tip text={shown ? t("This chat works on the project “{name}”", { name: shown }) : t("Auto lets Arc choose. Select a project to use it in your request.")}>
        <DropdownMenu.Trigger asChild>
          <button type="button" aria-label={shown ? t("Project: {name}", { name: shown }) : t("Project: Auto")} className={cx("inline-flex h-8 min-w-8 max-w-48 shrink-[4] items-center gap-1.5 rounded-lg px-2 text-[12.5px]", shown ? "bg-accent-soft text-accent" : "text-muted hover:bg-panel hover:text-ink")}>
            <FolderGit2 size={15} className="shrink-0" />
            {/* 0.5's label (6c, rc.1 4.15): «Auto · Project» until a project is chosen, then its name. */}
            <span className="truncate">{shown ?? t("Auto · Project")}</span>
            <ChevronDown size={13} className="shrink-0" />
          </button>
        </DropdownMenu.Trigger>
      </Tip>
      <DropdownMenu.Portal>
        <DropdownMenu.Content side="top" align="start" sideOffset={6} className={cx(menuContent, "max-h-80 w-72 overflow-y-auto")}>
          <DropdownMenu.Item onSelect={() => onChange(null)} className={cx(menuItem, "items-start")}>
            <span className="mt-0.5 w-4">{project == null && <Check size={14} />}</span>
            <span>
              <span className="font-medium">{t("Auto")}</span>
              <span className="block text-[11.5px] text-faint">{t("Let Arc choose")}</span>
            </span>
          </DropdownMenu.Item>
          <DropdownMenu.Label className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide text-faint uppercase">{t("Projects")}</DropdownMenu.Label>
          {list.state === "loading" && (
            <p className="flex items-center gap-1.5 px-2 py-1.5 text-[12.5px] text-faint">
              <Loader2 size={13} className="arc-spin" />
              {t("Loading projects…")}
            </p>
          )}
          {list.state === "failed" && <p className="px-2 py-1.5 text-[12.5px] text-faint">{t("List unavailable. Reopen to retry.")}</p>}
          {list.state === "ready" && !projects.length && !extra.length && <p className="px-2 py-1.5 text-[12.5px] text-faint">{t("No projects available")}</p>}
          {extra.map(row)}
          {projects.map(row)}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

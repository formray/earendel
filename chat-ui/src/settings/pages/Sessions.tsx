import { useCallback, useEffect, useState } from "react";
import { ArchiveRestore, Trash2 } from "lucide-react";
import type { Conversation } from "@/contract";
import { useLang, useT } from "@/i18n/i18n";
import { api, errorText, patchLocalConversation, toast, useStore } from "@/state/store";
import { when } from "@/ui/common";
import { ConfirmDelete } from "@/ui/Sidebar";
import { Button, IconButton, Notice, Select } from "@/kit";
import { Group, HostChoices, Page, Row } from "../controls";
import { PREFS, setPref, usePref } from "../prefs";
import { saveSettings } from "../v1";
import { FolderChoice } from "./FolderChoice";
import type { PageProps } from "./types";

export function Sessions({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <Archiving />}
      {sub === 1 && <Archived />}
      {sub === 2 && <NewProjects />}
    </Page>
  );
}

function Archiving() {
  const t = useT();
  return (
    <Group>
      <Row item="autoArchive">
        <HostChoices place="inline" what={t("Archive inactive chats")}>
        <Select
          label={t("Archive inactive chats")}
          value={usePref("EarendelAutoArchiveDays")}
          options={PREFS.EarendelAutoArchiveDays.choices.map((d) => ({ id: d, label: d === 0 ? t("Never") : t("After {n} days", { n: d }) }))}
          onChange={(v) => setPref("EarendelAutoArchiveDays", v)}
        />
        </HostChoices>
      </Row>
    </Group>
  );
}

/** The archived chats as the host lists them, newest first; restore, open or delete each. */
function Archived() {
  const t = useT();
  const lang = useLang();
  const local = useStore((s) => s.app.conversations);
  const [list, setList] = useState<Conversation[] | null>(null);
  const [error, setError] = useState<string>();
  const [del, setDel] = useState<Conversation | null>(null);
  const load = useCallback(() => {
    api()
      .listConversations({ archived: true, limit: 200 })
      .then((r) => setList(r.conversations))
      .catch((e) => setError(errorText(e)));
  }, []);
  useEffect(load, [load, local]);
  const restore = (c: Conversation) => {
    patchLocalConversation(c.id, { archived: false });
    setList((l) => l?.filter((x) => x.id !== c.id) ?? null);
    api().patchConversation(c.id, { archived: false }).catch((e) => toast(errorText(e)));
  };
  if (error) return <Notice tone="warn">{error}</Notice>;
  if (!list) return null;
  const shown = list.filter((c) => local[c.id]?.archived !== false).sort((a, b) => b.updated_at - a.updated_at);
  return (
    <Group footnote={t("Archived chats leave the sidebar but keep everything. Restore one to bring it back.")}>
      <Row item="archived" />
      {shown.map((c) => (
        <Row key={c.id} title={c.title} detail={when(c.updated_at, lang)}>
          <Button variant="quiet" onClick={() => (location.hash = `#/c/${c.id}`)}>
            {t("Open")}
          </Button>
          <Button variant="quiet" onClick={() => restore(c)}>
            <ArchiveRestore size={14} />
            {t("Restore")}
          </Button>
          <IconButton label={t("Delete")} onClick={() => setDel(c)}>
            <Trash2 size={14} />
          </IconButton>
        </Row>
      ))}
      {!shown.length && <Row title={t("No archived chats.")} />}
      {del && (
        <ConfirmDelete
          c={del}
          onClose={() => {
            setDel(null);
            load();
          }}
        />
      )}
    </Group>
  );
}

/** Where new projects go: the host's `person.projects_folder` (1.12.0), the same the introduction asks. */
function NewProjects() {
  const person = useStore((s) => s.settings?.person);
  if (!person) return null;
  return (
    <Group>
      <FolderChoice item="projectsFolder" path={person.projects_folder ?? ""} onChange={(p) => void saveSettings({ person: { ...person, projects_folder: p || null } })} />
    </Group>
  );
}

import { useState } from "react";
import { CircleX } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, IconButton } from "@/kit";
import { Group, HostChoices, Page, Row, type Say } from "../controls";
import { loadHostPrefs, setPref, usePref } from "../prefs";
import { Recorder } from "../Recorder";
import { shellCall } from "../shell";
import { obj, str } from "../host";
import { accelerator, choose, conflict, current, duplicates, parseStored, QUICK_ENTRY_STANDARD, refusalText, searchShortcuts, SHORTCUTS, type Combo, type Reason, type Saved } from "../shortcuts";
import type { PageProps } from "./types";

/** Saves the map. The host keeps it (`EarendelShortcuts`); in the app the shell writes it there, as it alone turns
 *  its menus' keys into the host's form (session 7, 921e91349): the page only gives the shell the menus' keys and
 *  then shows the host's map. Without the shell the page writes it itself. Null when saved, else why not. */
export async function saveShortcuts(next: Saved, combo?: Combo): Promise<Reason | null> {
  const apply = shellCall("setShortcuts");
  if (!apply) return setPref("EarendelShortcuts", next) ? null : { text: "Not saved: try again." };
  try {
    await apply(Object.fromEntries(SHORTCUTS.map((s) => [s.id, current(s.id, next) ? accelerator(current(s.id, next)!) : ""])));
  } catch (e) {
    const r = obj(e);
    return refusalText({ id: str(r.id) ?? "", reason: str(r.reason) ?? "", other: str(r.other) }, combo);
  }
  await loadHostPrefs();
  return null;
}

export function Shortcuts({ title, summary }: PageProps) {
  const t = useT();
  const saved = usePref("EarendelShortcuts");
  const quick = usePref("EarendelQuickEntryShortcut");
  const [query, setQuery] = useState("");
  const [say, setSay] = useState<Record<string, Say>>({});
  const [resetting, setResetting] = useState(false);
  const twice = duplicates(saved);
  const tell = (id: string, r: Reason | null) => setSay((x) => ({ ...x, [id]: r && { text: t(r.text, r.vars && { ...r.vars, other: t(r.vars.other ?? "") }), problem: true } }));
  const rows = searchShortcuts(query, saved, t);
  const groups = [...new Set(rows.map((r) => r.group))];
  return (
    <Page title={title} summary={summary}>
      <Group>
        <Row item="shortcutSearch">
          <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Name or keys")} aria-label={t("Search for a shortcut")} className="w-56 rounded-md border border-edge bg-raised px-2 py-1 text-[13px] focus-visible:outline-2 focus-visible:outline-accent" />
        </Row>
        <Row item="shortcutsReset" say={say.shortcutsReset}>
          <HostChoices place="inline" what={t("Shortcuts")}>
            <Button onClick={() => setResetting(true)}>{t("Restore all")}</Button>
          </HostChoices>
        </Row>
      </Group>
      <HostChoices what={t("Shortcuts")}>
      {groups.map((g) => (
        <Group key={g} title={t(g)}>
          {rows
            .filter((r) => r.group === g)
            .map((s) => (
              <Row key={s.id} title={t(s.title)} say={say[s.id] ?? (twice.has(s.id) ? { text: t("Used twice: change one of them."), problem: true } : null)}>
                <Recorder
                  combo={current(s.id, saved)}
                  label={t(s.title)}
                  onPick={(c) => {
                    const why = conflict(s.id, c, saved, parseStored(quick || QUICK_ENTRY_STANDARD));
                    if (why) return setSay((x) => ({ ...x, [s.id]: { text: t(why.text, why.vars && { ...why.vars, other: t(why.vars.other ?? "") }), problem: true } }));
                    void saveShortcuts(choose(s.id, c, saved), c).then((r) => tell(s.id, r));
                  }}
                />
                <IconButton label={t("No shortcut")} onClick={() => void saveShortcuts(choose(s.id, null, saved)).then((r) => tell(s.id, r))}>
                  <CircleX size={15} />
                </IconButton>
              </Row>
            ))}
        </Group>
      ))}
      {!rows.length && <p className="px-1 text-[13px] text-faint">{t("No results")}</p>}
      </HostChoices>
      {resetting && (
        <ConfirmDialog
          title={t("Restore all shortcuts?")}
          text={t("The initial key combinations come back; Quick Entry has its own.")}
          action={t("Restore all")}
          onConfirm={() => void saveShortcuts({}).then((r) => setSay(r ? { shortcutsReset: { text: t(r.text, r.vars), problem: true } } : {}))}
          onClose={() => setResetting(false)}
        />
      )}
    </Page>
  );
}

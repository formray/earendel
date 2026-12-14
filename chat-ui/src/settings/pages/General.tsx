import { useRef, useState } from "react";
import { useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { ArcAvatar, PersonAvatar } from "../Avatars";
import { ownInitials, squareAvatar } from "../avatar";
import { Group, HostChoices, NeedsApp, Page, Row, type Say } from "../controls";
import { setPref, usePref } from "../prefs";
import { shellCall } from "../shell";
import { ProfileRows } from "../Profile";
import { Recorder } from "../Recorder";
import { current, parseStored, QUICK_ENTRY_STANDARD, stored } from "../shortcuts";
import { saveSettings } from "../v1";
import type { PageProps } from "./types";
import { runCommand } from "@/frame/shell";
import { Button, Field, Segmented, Switch } from "@/kit";

/** «Like the Mac»: the first of the browser's languages that the chat speaks. */
export function macLanguage(languages: readonly string[]): "it" | "en" {
  for (const l of languages) {
    if (l.toLowerCase().startsWith("it")) return "it";
    if (l.toLowerCase().startsWith("en")) return "en";
  }
  return "en";
}

export function General({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <Language />}
      {sub === 1 && <Work />}
      {sub === 2 && <You />}
      {sub === 3 && <Arc />}
      {sub === 4 && <QuickEntry />}
      {sub === 5 && <Introduction />}
    </Page>
  );
}

function Language() {
  const t = useT();
  const saved = usePref("EarendelLanguage");
  const language = useStore((x) => x.settings?.language);
  const host = language === "it" || language === "en" ? language : undefined;
  // The host's language wins when an import or another window changed it; «Like the Mac» stays while they agree.
  const choice = !host || (saved === "system" ? host === macLanguage(navigator.languages) : saved === host) ? saved : host;
  // Said in the new language: the text is translated when drawn, not when picked.
  const [changed, setChanged] = useState(false);
  const say: Say = changed ? { text: t("Changed now: the chat and the menus. The Mac’s own panels (Open, Save, About) follow when Earendel restarts.") } : null;
  const restart = shellCall("relaunch");
  const pick = (v: "system" | "it" | "en") => {
    setPref("EarendelLanguage", v);
    void saveSettings({ language: v === "system" ? macLanguage(navigator.languages) : v });
    setChanged(true);
  };
  return (
    <Group>
      <Row item="language" say={say} below={say && restart ? <Button onClick={() => void restart()}>{t("Restart now")}</Button> : undefined}>
        <Segmented label={t("Language")} value={choice} options={[{ id: "system", label: t("Like the Mac") }, { id: "it", label: "Italiano" }, { id: "en", label: "English" }]} onChange={pick} />
      </Row>
    </Group>
  );
}

function Work() {
  const t = useT();
  const awake = usePref("keepMacAwakeWhileArcWorks");
  const can = !!shellCall("keepAwake");
  return (
    <Group>
      <Row item="awake">
        {can ? (
          <HostChoices place="inline" what={t("Keep the Mac awake")}>
            <Switch label={t("Keep the Mac awake")} checked={awake} onChange={(v) => setPref("keepMacAwakeWhileArcWorks", v)} />
          </HostChoices>
        ) : (
          <NeedsApp />
        )}
      </Row>
    </Group>
  );
}

function You() {
  const t = useT();
  const kind = usePref("EarendelPersonAvatar");
  const person = useStore((s) => s.settings?.person);
  const initials = usePref("EarendelPersonInitials");
  const image = useStore((s) => s.settings?.avatar);
  const input = useRef<HTMLInputElement>(null);
  return (
    <Group>
      <Row item="personKind">
        <PersonAvatar size={36} />
        <Segmented label={t("Avatar type")} value={kind} options={[{ id: "initials", label: t("Initials") }, { id: "image", label: t("Image") }]} onChange={(v) => setPref("EarendelPersonAvatar", v)} />
      </Row>
      <Row item="name">
        {person && <Field label={t("Name")} value={person.name} placeholder={t("Your name")} onSave={(v) => void saveSettings({ person: { ...(useStore.getState().settings?.person ?? person), name: v.trim() } })} />}
      </Row>
      <ProfileRows />
      <Row item="initials">
        <Field label={t("Initials")} value={initials} width="w-20" onSave={(v) => setPref("EarendelPersonInitials", ownInitials(v))} />
      </Row>
      <Row item="image">
        {image && <img src={image} alt="" className="h-9 w-9 rounded-full object-cover" />}
        <input
          ref={input}
          type="file"
          accept="image/png,image/jpeg,image/gif,image/webp,image/heic"
          hidden
          onChange={async (e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (!f) return;
            await saveSettings({ avatar: await squareAvatar(f) });
            setPref("EarendelPersonAvatar", "image");
          }}
        />
        <Button onClick={() => input.current?.click()}>{t("Choose…")}</Button>
        {image && (
          <Button
            variant="quiet"
            onClick={() => {
              void saveSettings({ avatar: null });
              setPref("EarendelPersonAvatar", "initials");
            }}
          >
            {t("Remove")}
          </Button>
        )}
      </Row>
    </Group>
  );
}

function Arc() {
  const t = useT();
  const kind = usePref("EarendelArcAvatar");
  return (
    <Group>
      <Row item="arcKind">
        <ArcAvatar size={36} />
        <Segmented label={t("Arc’s avatar")} value={kind} options={[{ id: "circle", label: t("Earendel circle") }, { id: "particles", label: t("Particles") }]} onChange={(v) => setPref("EarendelArcAvatar", v)} />
      </Row>
    </Group>
  );
}

function QuickEntry() {
  const t = useT();
  const on = usePref("EarendelQuickEntryEnabled");
  const keys = usePref("EarendelQuickEntryShortcut") || QUICK_ENTRY_STANDARD;
  const [say, setSay] = useState<Say>(null);
  const apply = shellCall("setQuickEntry");
  const dictation = current("dictation", usePref("EarendelShortcuts"));
  if (!apply) {
    return (
      <Group>
        <Row item="quickEntry">
          <NeedsApp />
        </Row>
        <Row item="quickEntryShortcut">
          <NeedsApp />
        </Row>
      </Group>
    );
  }
  /** The shell registers the global key; a refused one is not saved and the one before stays. */
  const save = async (enabled: boolean, shortcut: string) => {
    const r = await apply({ enabled, shortcut, dictationShortcut: dictation ? stored(dictation) : "" });
    if (!r.ok) return setSay({ text: r.conflict ?? t("macOS did not accept this combination."), problem: true });
    setPref("EarendelQuickEntryEnabled", enabled);
    setPref("EarendelQuickEntryShortcut", shortcut === QUICK_ENTRY_STANDARD ? "" : shortcut);
    setSay(null);
  };
  return (
    <Group>
      <Row item="quickEntry">
        <Switch label={t("Quick Entry from any app")} checked={on} onChange={(v) => void save(v, keys)} />
      </Row>
      <Row item="quickEntryShortcut" say={say}>
        <Recorder combo={parseStored(keys)} label={t("Quick Entry shortcut")} onPick={(c) => void save(on, stored(c))} />
        <Button variant="quiet" onClick={() => void save(on, QUICK_ENTRY_STANDARD)}>
          {t("Reset")}
        </Button>
      </Row>
    </Group>
  );
}

function Introduction() {
  const t = useT();
  return (
    <Group>
      <Row item="redoOnboarding">
        <Button onClick={() => runCommand("onboarding")}>{t("Redo")}</Button>
      </Row>
    </Group>
  );
}

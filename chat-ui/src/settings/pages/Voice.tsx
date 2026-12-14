import { plural, translate, useLang, useT, msg, type Lang } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { useState } from "react";
import { CircleX } from "lucide-react";
import { Button, IconButton, Select, Switch } from "@/kit";
import { Group, HostChoices, NeedsApp, Page, Row, type Say } from "../controls";
import { Recorder } from "../Recorder";
import { shellCall } from "../shell";
import { choose, conflict, current, parseStored, QUICK_ENTRY_STANDARD, type Combo, type Reason } from "../shortcuts";
import { saveShortcuts } from "./Shortcuts";
import { PREFS, setPref, usePref } from "../prefs";
import { saveSettings } from "../v1";
import { useVoicePreview } from "../voicePreview";
import type { PageProps } from "./types";

/** Kokoro's voices (engine tts.rs); until one is picked the chat's default speaks: Sara in Italian, Heart in English. */
const VOICES = [
  { id: "it", label: msg("Sara, Italian") },
  { id: "im_nicola", label: msg("Nicola, Italian") },
  { id: "af_heart", label: msg("Heart, English") },
  { id: "am_michael", label: msg("Michael, English") },
];

export function Voice({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 ? <Dictation /> : <ReadingAloud />}
    </Page>
  );
}

function Dictation() {
  const t = useT();
  const lang = useLang();
  return (
    <Group>
      <HostChoices place="row" what={t("Dictation")}>
      <Row item="dictation">
        <Switch label={t("Dictation")} checked={usePref("EarendelVoiceDictation")} onChange={(v) => setPref("EarendelVoiceDictation", v)} />
      </Row>
      </HostChoices>
      <DictationShortcut />
      <HostChoices place="row" what={t("Dictation")}>
      <Row item="voiceLanguage">
        <Select
          label={t("Dictation language")}
          value={usePref("EarendelVoiceLanguage")}
          options={[{ id: "auto", label: t("Automatic") }, { id: "it", label: msg("Italiano") }, { id: "en", label: msg("English") }]}
          onChange={(v) => setPref("EarendelVoiceLanguage", v)}
        />
      </Row>
      <Row item="voiceMax">
        <Select
          label={t("Maximum recording length")}
          value={usePref("EarendelVoiceMaxSeconds")}
          options={PREFS.EarendelVoiceMaxSeconds.choices.map((s) => ({ id: s, label: recordingLength(lang, s) }))}
          onChange={(v) => setPref("EarendelVoiceMaxSeconds", v)}
        />
      </Row>
      </HostChoices>
    </Group>
  );
}

/** The key of Quick Entry's microphone (0.5's recorder here, ⌘D): the same entry as Settings › Shortcuts'
 *  «Dictate in Quick Entry», saved the same way. The panel is the app's, so a plain browser has none. */
function DictationShortcut() {
  const t = useT();
  const saved = usePref("EarendelShortcuts");
  const quick = usePref("EarendelQuickEntryShortcut");
  const [say, setSay] = useState<Say>(null);
  if (!shellCall("setShortcuts")) {
    return (
      <Row item="dictationShortcut">
        <NeedsApp />
      </Row>
    );
  }
  const tell = (r: Reason | null) => setSay(r && { text: t(r.text, r.vars && { ...r.vars, other: t(r.vars.other ?? "") }), problem: true });
  const pick = (c: Combo | null) => {
    const why = c && conflict("dictation", c, saved, parseStored(quick || QUICK_ENTRY_STANDARD));
    if (why) return tell(why);
    void saveShortcuts(choose("dictation", c, saved), c ?? undefined).then(tell);
  };
  return (
    <Row item="dictationShortcut" say={say}>
      <HostChoices place="inline" what={t("Shortcuts")}>
        <Recorder combo={current("dictation", saved)} label={t("Dictation shortcut")} onPick={pick} />
        <IconButton label={t("No shortcut")} onClick={() => pick(null)}>
          <CircleX size={15} />
        </IconButton>
      </HostChoices>
    </Row>
  );
}

function ReadingAloud() {
  const t = useT();
  const voice = useStore((s) => s.settings?.voice);
  const lang = useStore((s) => s.settings?.language);
  const preview = useVoicePreview();
  if (!voice) return null;
  const standard = lang === "it" ? "it" : "af_heart";
  const chosen = voice.voice ?? standard;
  return (
    <Group>
      <Row item="readAloud">
        <Switch label={t("Read answers aloud")} checked={voice.enabled} onChange={(v) => void saveSettings({ voice: { ...voice, enabled: v } })} />
      </Row>
      <Row item="voiceName" say={preview.problem ? { text: t(preview.problem), problem: true } : null}>
        <Select label={t("Voice")} value={chosen} options={VOICES.map((v) => ({ id: v.id, label: t(v.label) }))} onChange={(v) => void saveSettings({ voice: { ...voice, voice: v } })} />
        <Button aria-label={preview.state === "idle" ? t("Listen to the chosen voice") : undefined} onClick={() => preview.toggle(chosen)}>
          {preview.state === "idle" ? t("Listen") : t("Stop")}
        </Button>
      </Row>
    </Group>
  );
}

/** A recording's longest length in words: «30 seconds», «1 minute» (never «1 minutes»), «No limit» for 0. */
export function recordingLength(lang: Lang, s: number) {
  if (s === 0) return translate(lang, "No limit");
  return s < 60 ? plural(lang, s, "1 second", "{n} seconds") : plural(lang, s / 60, "1 minute", "{n} minutes");
}

import { useState } from "react";
import type { PatchSettings } from "@/contract";
import { useT, msg } from "@/i18n/i18n";
import { Select, Switch } from "@/kit";
import { useStore } from "@/state/store";
import { Group, HostMissing, Page, Row, type Say } from "../controls";
import { PERSONALITIES } from "../arc";
import { clean, personDefaults, type ChatParams } from "../chatControls";
import { ModelParams, SystemPromptField } from "../ModelParams";
import { UserVariables } from "../UserVariables";
import { saveSettings } from "../v1";
import { ArcGate } from "./ArcGate";
import type { PageProps } from "./types";

const PERSONALITY: Record<(typeof PERSONALITIES)[number], string> = { "": msg("As always"), concisa: msg("Concise"), calorosa: msg("Warm"), didattica: msg("Teaching"), tecnica: msg("Technical") };

/** Every IANA zone the browser knows, the Mac's first. */
const zones = () => (typeof Intl.supportedValuesOf === "function" ? Intl.supportedValuesOf("timeZone") : []);

export function Chat({ sub, title, summary }: PageProps) {
  if (sub === 4)
    return (
      <Page title={title} summary={summary}>
        <Group>
          <UserVariables />
        </Group>
      </Page>
    );
  if (sub >= 2) return <Defaults sub={sub} title={title} summary={summary} />;
  return <Arc sub={sub} title={title} summary={summary} />;
}

/**
 * The person's defaults for every chat (host 1.31.0 on /settings: `system_prompt` and `params`). A parameter
 * changes one at a time, on top of what the host last answered, so two quick edits never undo each other.
 */
function Defaults({ sub, title, summary }: PageProps) {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const mine = personDefaults(settings);
  const setParam = <K extends keyof ChatParams>(key: K, value: ChatParams[K] | undefined) => {
    const now = personDefaults(useStore.getState().settings)?.params ?? {};
    void saveSettings({ params: clean({ ...now, [key]: value }) } as PatchSettings);
  };
  const setSystem = (v: string) => void saveSettings({ system_prompt: v.trim() === "" ? null : v } as PatchSettings);
  return (
    <Page title={title} summary={summary}>
      {!settings ? null : mine === undefined ? (
        <HostMissing what={title} detail={t("Earendel’s host does not keep these defaults yet. They will work when the host is updated; nothing has been changed.")} />
      ) : (
        <Group footnote={t("A chat’s own value, set in the chat, wins over these.")}>
          {sub === 2 && <Row item="systemPrompt" below={<SystemPromptField label={t("System prompt")} value={mine.system} onSave={setSystem} />} />}
          {sub === 3 && <ModelParams value={mine.params} onSet={setParam} />}
        </Group>
      )}
    </Page>
  );
}

function Arc({ sub, title, summary }: PageProps) {
  const t = useT();
  const [say, setSay] = useState<Say>(null);
  const mac = Intl.DateTimeFormat().resolvedOptions().timeZone;
  return (
    <Page title={title} summary={summary}>
      <ArcGate>
        {(arc, save) => {
          const done = (r: string | null) => setSay(r ? { text: t(r), problem: true } : { text: t("Applies from the next answer.") });
          return (
            <Group>
              {sub === 0 && (
                <Row item="personality" say={say}>
                  <Select label={t("Arc’s personality")} value={arc.personality} options={PERSONALITIES.map((id) => ({ id, label: t(PERSONALITY[id]) }))} onChange={(v) => void save({ personality: v }).then(done)} />
                </Row>
              )}
              {sub === 0 && (
                <Row item="formatAnswersInChat" say={say}>
                  <Switch label={t("Answers in a format stay in the chat")} checked={arc.format_answers_in_chat} onChange={(v) => void save({ format_answers_in_chat: v }).then(done)} />
                </Row>
              )}
              {sub === 1 && (
                <Row item="timeZone" say={say}>
                  <Select
                    label={t("Time zone")}
                    value={arc.time_zone}
                    options={[{ id: "", label: t("Like the Mac ({zone})", { zone: mac }) }, ...zones().map((z) => ({ id: z, label: z.replaceAll("_", " ") }))]}
                    onChange={(v) => void save({ time_zone: v }).then(done)}
                  />
                </Row>
              )}
            </Group>
          );
        }}
      </ArcGate>
    </Page>
  );
}

import { useState } from "react";
import { Eye } from "lucide-react";
import { levelName, useLang, useT, msg } from "@/i18n/i18n";
import type { ModelList } from "@/contract";
import { useStore } from "@/state/store";
import { Badge, Select } from "@/kit";
import { HELPER_EFFORTS, type ArcSettings } from "../arc";
import { Group, Page, Row, type Say } from "../controls";
import { saveSettings } from "../v1";
import { LimitRow } from "./Advanced";
import { ArcGate } from "./ArcGate";
import { CloudProviders } from "../CloudProviders";
import { Fallback } from "../FallbackModel";
import { ModelLibrary } from "../ModelLibrary";
import { modelName } from "@/ui/modelLabel";
import { useHostRead } from "../host";
import { autoLabel, parseJobDefaults } from "../jobDefault";
import type { PageProps } from "./types";


export function Models({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <OnTheMac />}
      {sub === 1 && <CloudProviders />}
      {sub === 2 && <Subagents />}
      {sub === 3 && <Fallback />}
    </Page>
  );
}

/** On the Mac: the three levels first (model, state, size, context, download), then how each model
 *  reasons and the default, then This Mac and the library (host routes). One place per fact: the
 *  levels' cards say what is on disk and in memory, the reasoning group says how each one thinks. */
function OnTheMac() {
  return <ModelLibrary afterLevels={<Reasoning />} />;
}

function Reasoning() {
  const t = useT();
  const lang = useLang();
  const models = useStore((x) => x.models);
  const s = useStore((x) => x.settings);
  const list = (models?.models ?? []).filter((m) => !m.cloud);
  const def = list.find((m) => m.id === models?.default) ?? list[0];
  if (!list.length) return null;
  return (
    <Group title={t("Reasoning")}>
      {list.map((m) => (
        <Row key={m.id} title={modelName(m)} detail={m.reasoning.length > 0 ? m.reasoning.map((r) => levelName(lang, r)).join(" · ") : t("No reasoning levels")}>
          {m.vision && <Eye size={14} className="text-faint" aria-label={t("sees pictures")} />}
          {m.id === models?.default && <Badge>{t("default")}</Badge>}
        </Row>
      ))}
      {def && def.reasoning.length > 0 && s && (
        <Row item="defaultReasoning">
          <Select
            label={t("Default reasoning")}
            value={s.reasoning_default ?? ""}
            options={[{ id: "", label: t("Auto") }, ...def.reasoning.map((r) => ({ id: r.id, label: levelName(lang, r) }))]}
            onChange={(v) => void saveSettings({ reasoning_default: v || null })}
          />
        </Row>
      )}
    </Group>
  );
}

const EFFORT: Record<ArcSettings["helper_effort"], string> = { normal: msg("Normal"), off: msg("Off: answers at once"), deep: msg("Deep: thinks more") };
const JOB_LEVELS = [
  { id: "auto", label: msg("Automatic (default)") },
  { id: "spento", label: msg("Off: answers at once") },
  { id: "acceso", label: msg("On: reasons as much as it needs") },
];

/** One empty list, so a read before the engine lists any gives React the same value each time (a new `[]` per
 *  read is an uncached `useSyncExternalStore` snapshot: extra renders, a possible loop). */
const NO_MODELS: ModelList["models"] = [];

/** The models the chat API lists, for a choice. */
export function useListedModels() {
  return useStore((x) => x.models?.models ?? NO_MODELS);
}

function Subagents() {
  const t = useT();
  const lang = useLang();
  const models = useListedModels();
  // What Automatic means for each model's jobs: the engine's own row, never a fixed string.
  const jobDefaults = useHostRead("/reasoning", parseJobDefaults).data;
  const [say, setSay] = useState<Say>(null);
  const done = (r: string | null) => setSay(r ? { text: t(r), problem: true } : { text: t("Applies from the next job.") });
  return (
    <ArcGate>
      {(arc, save) => (
        <>
          <Group footnote={say?.text}>
            <LimitRow k="max_helpers" value={arc.max_helpers} onChange={(v) => void save({ max_helpers: v }).then(done)} />
            <LimitRow k="helper_turns" value={arc.helper_turns} onChange={(v) => void save({ helper_turns: v }).then(done)} />
            <Row item="helperEffort">
              <Select label={t("How much a subagent thinks")} value={arc.helper_effort} options={HELPER_EFFORTS.map((id) => ({ id, label: t(EFFORT[id]) }))} onChange={(v) => void save({ helper_effort: v }).then(done)} />
            </Row>
          </Group>
          <Group title={t("How much Arc thinks while it works")}>
            <Row item="jobThinking" />
            {models
              .filter((m) => m.slot && !m.cloud)
              .map((m) => (
                <Row key={m.id} title={modelName(m)}>
                  <Select
                    label={m.name}
                    value={arc.job_thinking[m.id] ?? "auto"}
                    options={[...JOB_LEVELS.map((l) => ({ id: l.id, label: l.id === "auto" ? autoLabel(lang, jobDefaults?.[m.id]) : t(l.label) })), ...extra(arc.job_thinking[m.id])]}
                    onChange={(v) => {
                      const next = { ...arc.job_thinking };
                      if (v === "auto") delete next[m.id];
                      else next[m.id] = v;
                      void save({ job_thinking: next }).then(done);
                    }}
                  />
                </Row>
              ))}
          </Group>
        </>
      )}
    </ArcGate>
  );
}

/** A named effort saved earlier (`effort:<value>`) stays choosable; the full list comes from `/reasoning`. */
const extra = (level?: string) => (level?.startsWith("effort:") ? [{ id: level, label: level.slice(7) }] : []);


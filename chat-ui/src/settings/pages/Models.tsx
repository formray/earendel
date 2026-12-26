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
import { ModelLogo } from "../ModelLogo";
import { ModelLibrary } from "../ModelLibrary";
import { settingsItem } from "../registry";
import { availableLevel, modelName, modelParts, modelShort } from "@/ui/modelLabel";
import { useHostRead } from "../host";
import { autoLabel, parseJobDefaults } from "../jobDefault";
import type { PageProps } from "./types";


export function Models({ sub, title, summary, targetItem, visit }: PageProps) {
  if (sub === 0 || sub === 4) {
    return (
      <div className="mx-auto max-w-[720px] pb-10">
        <ModelLibrary discover={sub === 4} targetItem={targetItem} visit={visit} afterLevels={<Reasoning />} />
      </div>
    );
  }
  return (
    <Page title={title} summary={summary}>
      {sub === 1 && <CloudProviders />}
      {sub === 2 && <Subagents />}
      {sub === 3 && <Fallback />}
    </Page>
  );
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
    <Group>
      <details className="border-b border-line">
        <summary className="focus-ring cursor-pointer px-4 py-3 text-[13px] font-medium">{t("Reasoning by model")}</summary>
        {list.map((m) => (
          <Row key={m.id} title={<span className="flex min-w-0 items-center gap-2 [overflow-wrap:anywhere]"><ModelLogo model={m} size={20} />{modelName(m)}</span>} detail={m.reasoning.length > 0 ? m.reasoning.map((r) => levelName(lang, r)).join(" · ") : t("No reasoning levels")}>
            {m.vision && <Eye size={14} className="text-faint" aria-label={t("sees pictures")} />}
            {m.id === models?.default && <Badge>{t("default")}</Badge>}
          </Row>
        ))}
      </details>
      {def && def.reasoning.length > 0 && s && (
        <Row item="defaultReasoning">
          <Select
            label={t("Default reasoning")}
            value={availableLevel(s.reasoning_default, def.reasoning) ?? ""}
            options={[{ id: "", label: t("Auto") }, ...def.reasoning.map((r) => ({ id: r.id, label: levelName(lang, r) }))]}
            onChange={(v) => void saveSettings({ reasoning_default: v || null })}
          />
        </Row>
      )}
    </Group>
  );
}

const EFFORT: Record<ArcSettings["helper_effort"], string> = { normal: msg("Normal"), off: msg("Off: answers at once"), deep: msg("Deep: thinks more") };
/** Job settings store switches directly and named efforts with a prefix. Auto removes the key. */
const jobValue = (id: string) => id === "spento" || id === "acceso" ? id : `effort:${id}`;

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
          <Group footnote={say && <span role={say.problem ? "alert" : "status"} className={say.problem ? "text-warn" : undefined}>{say.text}</span>}>
            <LimitRow item="maxHelpers" k="max_helpers" value={arc.max_helpers} onChange={(v) => void save({ max_helpers: v }).then(done)} />
            <LimitRow item="helperTurns" k="helper_turns" value={arc.helper_turns} onChange={(v) => void save({ helper_turns: v }).then(done)} />
            <Row item="helperEffort">
              <Select label={t("How much a subagent thinks")} value={arc.helper_effort} options={HELPER_EFFORTS.map((id) => ({ id, label: t(EFFORT[id]) }))} onChange={(v) => void save({ helper_effort: v }).then(done)} />
            </Row>
          </Group>
          <section data-setting="jobThinking" className="@container rounded-lg data-[found=true]:bg-accent-soft/60">
            <h2 className="px-1 text-[13px] font-semibold">{t("How much Arc thinks while it works")}</h2>
            <p className="mt-1 mb-2 px-1 text-[12.5px] text-muted">{t(settingsItem("jobThinking").detail)}</p>
            <div className="divide-y divide-line/55">
              {models
                .filter((m) => m.slot && !m.cloud)
                .map((m) => {
                  const saved = arc.job_thinking[m.id]?.replace(/^effort:/, "");
                  const selected = availableLevel(saved, m.reasoning);
                  return (
                    <div key={m.id} className="flex min-h-[60px] flex-col items-start justify-between gap-2 px-1 py-2 @min-[460px]:flex-row @min-[460px]:items-center">
                      <div className="flex min-w-0 items-center gap-2">
                        <ModelLogo model={m} />
                        <div className="min-w-0 [overflow-wrap:anywhere]">
                          <p className="text-[14px] font-semibold">{modelShort(m)}</p>
                          <p className="text-[12.5px] text-muted">{modelParts(m).level}</p>
                        </div>
                      </div>
                      <Select
                        label={m.name}
                        disabled={!m.reasoning.length}
                        value={selected ? jobValue(selected) : "auto"}
                        options={[
                          { id: "auto", label: autoLabel(lang, jobDefaults?.[m.id]) },
                          ...m.reasoning.map((l) => ({
                            id: jobValue(l.id),
                            label: l.id === "spento" ? t("Off: answers at once") : l.id === "acceso" ? t("On: reasons as much as it needs") : levelName(lang, l),
                          })),
                        ]}
                        onChange={(v) => {
                          const next = { ...arc.job_thinking };
                          if (v === "auto") delete next[m.id];
                          else next[m.id] = v;
                          void save({ job_thinking: next }).then(done);
                        }}
                      />
                    </div>
                  );
                })}
            </div>
          </section>
        </>
      )}
    </ArcGate>
  );
}

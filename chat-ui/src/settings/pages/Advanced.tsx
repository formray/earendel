import { useState } from "react";
import { useT, msg } from "@/i18n/i18n";
import { Select, Switch } from "@/kit";
import { LIMITS, type LimitKey } from "../arc";
import { Group, HostMissing, Page, Row, type Say } from "../controls";
import { useOnePlan } from "../developer";
import { ArcGate } from "./ArcGate";
import type { PageProps } from "./types";

/** The limits on this page; the subagents' two are on Models › Subagents. */
export const LIMIT_TITLE: Record<LimitKey, string> = {
  max_turns: msg("Maximum steps of a job"),
  generation_retries: msg("Retries if the model stops"),
  read_limit_kb: msg("Maximum reading of a file (KB)"),
  output_excerpt_bytes: msg("Command output shown to Arc (bytes)"),
  max_helpers: msg("Subagents in parallel"),
  helper_turns: msg("Maximum steps of a subagent"),
};
const SHOWN: LimitKey[] = ["max_turns", "generation_retries", "read_limit_kb", "output_excerpt_bytes"];

export const steps = (k: LimitKey) => {
  const l = LIMITS[k];
  return Array.from({ length: Math.floor((l.max - l.min) / l.step) + 1 }, (_, i) => l.min + i * l.step);
};

export function Advanced({ sub, title, summary }: PageProps) {
  const t = useT();
  const [say, setSay] = useState<Say>(null);
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <ProjectEngine />}
      {sub === 1 && (
        <ArcGate>
          {(arc, save) => (
            <Group footnote={say?.text}>
              <Row item="limits" />
              {SHOWN.map((k) => (
                <LimitRow key={k} k={k} value={arc[k]} onChange={(v) => void save({ [k]: v }).then((r) => setSay(r ? { text: t(r), problem: true } : { text: t("Applies from the next job.") }))} />
              ))}
            </Group>
          )}
        </ArcGate>
      )}
    </Page>
  );
}

/** «One-plan-per-round development» (SettingsWindow.swift `onePlanChanged`): the host's developer-settings. */
function ProjectEngine() {
  const t = useT();
  const engine = useOnePlan();
  const [say, setSay] = useState<Say>(null);
  if (engine.missing)
    return (
      <Group>
        <Row item="onePlan" />
        <div className="px-4 pb-3">
          <HostMissing what={t("The project engine")} />
        </div>
      </Group>
    );
  return (
    <Group>
      <Row item="onePlan" say={say ?? (engine.error ? { text: engine.error, problem: true } : null)}>
        {engine.on !== undefined && (
          <Switch
            label={t("One-plan-per-round development")}
            checked={engine.on}
            onChange={async (on) => {
              const reason = await engine.set(on);
              setSay(
                reason
                  ? { text: t("Setting not saved: {reason}", { reason }), problem: true }
                  : { text: on ? t("On from the next project request.") : t("Off: from the next project request Arc works with the tools.") },
              );
            }}
          />
        )}
      </Row>
    </Group>
  );
}

/** One limit with its range and usual value (today's number field, as a list of its steps). */
export function LimitRow({ k, value, onChange, item }: { k: LimitKey; value: number; onChange: (v: number) => void; item?: string }) {
  const t = useT();
  return (
    <Row item={item} title={t(LIMIT_TITLE[k])} detail={t("From {min} to {max}. Usually {n}.", { min: LIMITS[k].min, max: LIMITS[k].max, n: LIMITS[k].standard })}>
      <Select label={t(LIMIT_TITLE[k])} value={value} options={steps(k).map((n) => ({ id: n, label: String(n) }))} onChange={onChange} />
    </Row>
  );
}

import { useEffect, useState } from "react";
import { Globe, WifiOff } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Notice, Switch } from "@/kit";
import { CAPABILITIES_PATH, modelTitle, parseCapabilities, parseTool, PLACE, replaceTool, STATE, type CapabilityModel, type CapabilityTool } from "./capabilities";
import { Group, HostMissing, PageBody, Row } from "./controls";
import { hostSend, useHostRead } from "./host";
import { shellCall } from "./shell";

/** The Capabilities page (today's sidebar page; `register.tsx` mounts it at `#/capabilities` under the app's top bar). */
export function CapabilitiesPage() {
  const t = useT();
  const read = useHostRead(CAPABILITIES_PATH, parseCapabilities);
  // Rows the host answered after a switch, drawn over the reading they were answered on. A new reading (the
  // language changed, a reload) already holds the host's state, in the words of now: the answers, written in the
  // language of their moment, give way to it (rc.18 gate 2: a toggled row stayed English in Italian).
  // Same rule as ConnectorsPage.
  const [answered, setAnswered] = useState<{ on?: typeof read.data; rows: CapabilityTool[] }>({ rows: [] });
  const [problem, setProblem] = useState<string | null>(null);
  const page = read.data && (answered.on === read.data ? answered.rows.reduce(replaceTool, read.data) : read.data);

  const flip = async (tool: CapabilityTool, on: boolean) => {
    const r = await hostSend("POST", `${CAPABILITIES_PATH}/${encodeURIComponent(tool.id)}`, { on });
    const row = r.ok ? parseTool(r.value) : null;
    if (row) {
      setAnswered((a) => ({ on: read.data, rows: [...(a.on === read.data ? a.rows.filter((x) => x.id !== row.id) : []), row] }));
      setProblem(null);
    } else setProblem(r.ok ? t("The host answered something this page cannot read.") : r.reason);
  };

  return (
    <PageBody summary={t("What Arc can do on this Mac, where it works and what it is missing.")}>
      {read.missing && <HostMissing what={t("Capabilities")} />}
      {read.error && <Notice tone="warn">{read.error}</Notice>}
      {read.loading && !page && <p className="text-[13px] text-muted">{t("Loading…")}</p>}
      {problem && <Notice tone="warn">{problem}</Notice>}
      {page?.groups.map((g) => (
        <Group key={g.title} title={g.title}>
          {g.tools.map((tool) => (
            <ToolRow key={tool.id} tool={tool} onFlip={(on) => void flip(tool, on)} />
          ))}
        </Group>
      ))}
      {page && <Models models={page.models} />}
    </PageBody>
  );
}

function ToolRow({ tool, onFlip }: { tool: CapabilityTool; onFlip: (on: boolean) => void }) {
  const t = useT();
  return (
    <Row
      title={tool.title}
      detail={tool.detail}
      say={tool.reason ? { text: t("Reason: {reason}", { reason: tool.reason }), problem: tool.state === "unavailable" } : null}
      below={
        <div className="flex flex-wrap gap-1.5">
          <Badge>{t(PLACE[tool.place])}</Badge>
          <Badge>
            {tool.internet ? <Globe size={11} /> : <WifiOff size={11} />}
            {tool.internet ? t("Needs internet") : t("Without internet")}
          </Badge>
          {tool.id === "use_app" && <AppPermissions />}
        </div>
      }
    >
      {tool.switchable ? (
        <Switch label={tool.title} checked={tool.state === "active"} onChange={onFlip} />
      ) : (
        <Badge tone={tool.state === "active" ? "ok" : tool.state === "off" ? "plain" : "warn"}>{t(STATE[tool.state])}</Badge>
      )}
    </Row>
  );
}

type Grants = { accessibility: boolean; screen_recording: boolean };

/**
 * use_app's macOS permissions as the app reads them, and a button that has the app ask macOS again and
 * open System Settings at the first one still missing (founder 2026-12-10: Earendel is added to the lists
 * by macOS's own dialog, never by hand). Outside the app (a browser) there is nothing to show.
 */
function AppPermissions() {
  const t = useT();
  const read = shellCall("appPermissions");
  const ask = shellCall("askAppPermissions");
  const [grants, setGrants] = useState<Grants | null>(null);
  useEffect(() => {
    void read?.().then(setGrants);
  }, [read]);
  if (!grants || !ask) return null;
  const state = (on: boolean) => (on ? t("allowed") : t("not allowed"));
  const text = `${t("Accessibility")}: ${state(grants.accessibility)} · ${t("Screen Recording")}: ${state(grants.screen_recording)}`;
  return (
    <span className="flex w-full flex-wrap items-center gap-2 text-[12px] text-muted">
      <span>{text}</span>
      {!(grants.accessibility && grants.screen_recording) && (
        <button type="button" onClick={() => void ask().then(setGrants)} className="rounded px-1 py-0.5 text-accent hover:underline">
          {t("Ask macOS for the permissions")}
        </button>
      )}
    </span>
  );
}

function Models({ models }: { models?: CapabilityModel[] }) {
  const t = useT();
  const lang = useLang();
  const facts = (m: CapabilityModel) =>
    [m.slotText, m.context === undefined ? t("context not applicable") : t("context {n} tokens", { n: new Intl.NumberFormat(lang).format(m.context) }), m.loaded ? t("in memory") : ""].filter(Boolean).join(" · ");
  return (
    <Group title={t("Installed models")}>
      {!models?.length ? (
        <Row detail={models ? t("No models installed.") : t("The model engine is not answering: the list of models is not available.")} />
      ) : (
        models.map((m) => <Row key={m.name + m.quant} title={modelTitle(m)} detail={facts(m)} />)
      )}
    </Group>
  );
}

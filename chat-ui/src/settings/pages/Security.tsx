import { useState } from "react";
import { useT, msg } from "@/i18n/i18n";
import { ShieldAlert } from "lucide-react";
import { Button, cx, Menu, MenuItem, MenuLabel, Select, Switch } from "@/kit";
import { choices, type ArcSettings } from "../arc";
import { Group, Page, Row, type Say } from "../controls";
import { shellCall } from "../shell";
import { ArcGate, type Held } from "./ArcGate";
import type { PageProps } from "./types";

const LEVEL: Record<ArcSettings["terminal_level"], string> = { open: msg("Open (default)"), protected: msg("Protected"), ask: msg("Ask") };
const MODE: Record<ArcSettings["approval_mode"], string> = { never: msg("Never"), risky: msg("Only risky ones (recommended)"), always: msg("Always") };
const WAITS = [2, 5, 10, 15, 30];

export function Security({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      <ArcGate>{(arc, save, held) =>
          sub === 0 ? (
            <>
              <Waiting {...held} />
              <Commands arc={arc} save={save} />
            </>
          ) : (
            <Secrets arc={arc} save={save} />
          )
        }</ArcGate>
    </Page>
  );
}

type Props = { arc: ArcSettings; save: (patch: Partial<ArcSettings>) => Promise<string | null> };

function Commands({ arc, save }: Props) {
  const t = useT();
  const [say, setSay] = useState<Record<string, Say>>({});
  const result = (row: string, ok: string) => (r: string | null) => setSay((s) => ({ ...s, [row]: r ? { text: t(r), problem: true } : { text: ok } }));
  const setLevel = (level: ArcSettings["terminal_level"]) =>
    void save({ terminal_level: level }).then(
      result("terminalLevel", arc.terminal_level === "open" && level !== "open" ? t("Applies from the next job. The package copy the protected terminal uses without network downloads now: Python, Node and Rust libraries, about 0.25 GB (1.2 GB on disk).") : t("Applies from the next job.")),
    );
  const setMode = (mode: ArcSettings["approval_mode"]) => void save({ approval_mode: mode }).then(result("approvalMode", t("Applies from the next command.")));
  const level = choices("terminal_level", arc.terminal_level);
  const mode = choices("approval_mode", arc.approval_mode);
  return (
    <>
      <Group>
        <Row item="commandPolicy" />
        <Row item="terminalLevel" say={say.terminalLevel} below={<NeedsConfirm wider={level.confirmed.length > 0} />}>
          <Select label={t("Arc’s terminal")} value={arc.terminal_level} options={level.alone.map((id) => ({ id, label: t(LEVEL[id]) }))} onChange={setLevel} />
          <Loosen label={t("Ask to loosen Arc’s terminal…")} options={level.confirmed.map((id) => ({ id, label: t(LEVEL[id]), detail: id === "open" ? t(OPEN_TERMINAL) : undefined }))} onRequest={setLevel} />
        </Row>
        <Row item="approvalMode" say={say.approvalMode} below={<NeedsConfirm wider={mode.confirmed.length > 0} />}>
          <Select label={t("Command approval")} value={arc.approval_mode} options={mode.alone.map((id) => ({ id, label: t(MODE[id]) }))} onChange={setMode} />
          <Loosen label={t("Ask to loosen command approval…")} options={mode.confirmed.map((id) => ({ id, label: t(MODE[id]) }))} onRequest={setMode} />
        </Row>
        <Row item="approvalTimeout" say={say.approvalTimeout}>
          <Select label={t("Approval wait")} value={arc.approval_minutes} options={WAITS.map((m) => ({ id: m, label: t("{n} minutes", { n: m }) }))} onChange={(v) => void save({ approval_minutes: v }).then(result("approvalTimeout", t("Saved.")))} />
        </Row>
      </Group>
      <Group
        title={t("Always-allowed commands")}
        footnote={
          <>
            {say.allowedCommands && <span className={cx("mb-1 block text-[12.5px]", say.allowedCommands.problem ? "text-warn" : "text-ok")}>{say.allowedCommands.text}</span>}
            {t("The ones for which you chose “Always allow”. Remove one to make it ask again.")}
          </>
        }
      >
        {arc.allow_commands.length === 0 && <Row title={t("None yet")} detail={t("They appear when you answer “Always allow” on a command card.")} />}
        {arc.allow_commands.map((c) => (
          <Row key={c} title={c}>
            <Button variant="quiet" onClick={() => void save({ allow_commands: arc.allow_commands.filter((x) => x !== c) }).then(result("allowedCommands", t("It will ask again.")))}>
              {t("Remove")}
            </Button>
          </Row>
        ))}
      </Group>
    </>
  );
}

const OPEN_TERMINAL = msg("In jobs Arc will be able to use the network and read, change or delete everything your account can on this Mac, not only the project folder. “Review or undo” covers only the project folder.");
const NEEDS_SHELL = msg("Loosening is confirmed in Earendel’s app.");

/** A wider level is never a plain choice: the page asks, and the app shows the host's own description of
 *  the change in its window; only the person's yes applies it (N12.31, `confirmChange`). */
function Loosen<T extends string>({ label, options, onRequest }: { label: string; options: { id: T; label: string; detail?: string }[]; onRequest: (v: T) => void }) {
  const t = useT();
  if (!options.length) return null;
  const app = Boolean(shellCall("confirmChange"));
  const trigger = (
    <Button size="sm" variant="quiet" disabled={!app} aria-label={label}>
      <ShieldAlert size={13} aria-hidden />
      {t("Loosen…")}
    </Button>
  );
  if (!app) return trigger;
  return (
    <Menu align="end" label={label} trigger={trigger}>
      <MenuLabel>{t("Earendel asks you to confirm in its own window")}</MenuLabel>
      {options.map((o) => (
        <MenuItem key={o.id} onSelect={() => onRequest(o.id)}>
          <span className="flex max-w-[300px] flex-col">
            <span>{o.label}</span>
            {o.detail && <span className="text-[12px] leading-snug text-muted">{o.detail}</span>}
          </span>
        </MenuItem>
      ))}
    </Menu>
  );
}

/** Changes that loosen Arc's limits and wait for the app's yes («Allow always» on a card, a request from a
 *  page): what each changes in the host's words, and «Confirm in the app» where the app is. */
function Waiting({ held, confirm }: Held) {
  const t = useT();
  const [say, setSay] = useState<Say>(null);
  if (!held.length) return null;
  const app = Boolean(shellCall("confirmChange"));
  return (
    <Group
      title={t("Waiting for your confirmation")}
      footnote={
        <>
          {say && <span className="mb-1 block text-[12.5px] text-warn">{say.text}</span>}
          {app ? t("Earendel shows the change in its own window; only your yes applies it.") : t("Confirm it in Earendel’s app within two minutes of the request.")}
        </>
      }
    >
      {held.map((h) => (
        <Row key={h.id} title={h.lines.map((l) => `${l.label}: ${l.before} → ${l.after}`).join("; ")}>
          {app && (
            <Button size="sm" onClick={() => void confirm(h.id).then((r) => setSay(r ? { text: t(r), problem: true } : null))}>
              <ShieldAlert size={13} aria-hidden />
              {t("Confirm in the app")}
            </Button>
          )}
        </Row>
      ))}
    </Group>
  );
}

function NeedsConfirm({ wider }: { wider: boolean }) {
  const t = useT();
  return wider && !shellCall("confirmChange") ? <p className="text-[12px] text-muted">{t(NEEDS_SHELL)}</p> : null;
}

function Secrets({ arc, save }: Props) {
  const t = useT();
  const [say, setSay] = useState<Say>(null);
  return (
    <Group>
      <Row item="redactSecrets" say={say}>
        <Switch label={t("Hide secrets")} checked={arc.redact_secrets} onChange={(v) => void save({ redact_secrets: v }).then((r) => setSay(r ? { text: t(r), problem: true } : null))} />
      </Row>
    </Group>
  );
}

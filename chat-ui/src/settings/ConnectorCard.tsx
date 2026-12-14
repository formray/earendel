import { useEffect, useRef, useState } from "react";
import { ChevronRight, ExternalLink } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Badge, Button, ConfirmDialog, cx, Switch } from "@/kit";
import { connectorPath, parseConnector, parsePlan, rowControls, safeLink, stateText, toolsText, type Connector, type ConnectorPlan, type Words } from "./connectors";
import { hostSend, obj, str } from "./host";
import { UnityProjectPicker } from "./UnityProjectPicker";

type Ask = { title: string; text: string; action: string; danger?: boolean; go: () => void };

/** One connector's card (today's ConnectorRowView): its state, the switch, and the actions the host's row allows. */
export function ConnectorCard({ c, marked, onRow, open }: { c: Connector; marked: boolean; onRow: (row: Connector) => void; open: (url: string) => void }) {
  const t = useT();
  const say = (w: Words) => t(w.text, w.vars);
  const controls = rowControls(c);
  const [busy, setBusy] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [picking, setPicking] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [token, setToken] = useState("");
  const card = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (marked) card.current?.scrollIntoView({ block: "center" });
  }, [marked]);

  const fail = (reason: string) => onRow({ ...c, reason });
  /** Posts one action; the host answers the connector's new row, or why not. */
  const act = async (rest: string[], body: Record<string, unknown> = {}) => {
    setBusy(true);
    const r = await hostSend("POST", connectorPath(c.id, ...rest), body);
    setBusy(false);
    const row = r.ok ? parseConnector(r.value) : null;
    if (row) onRow(row);
    else fail(r.ok ? t("The local module is not answering.") : r.reason);
  };
  const planText = (plan: ConnectorPlan) => {
    const done = plan.steps.map((s) => `• ${s}`).join("\n");
    return plan.then.length ? `${done}\n\n${t("Then:")}\n${plan.then.map((s) => `• ${s}`).join("\n")}` : done;
  };

  const authorize = async () => {
    setBusy(true);
    const r = await hostSend("POST", connectorPath(c.id, "authorize"));
    setBusy(false);
    const link = r.ok ? safeLink(obj(r.value).url) : undefined;
    if (link) open(link);
    else fail(r.ok ? t("The service is not answering. Try again in a few seconds.") : r.reason);
  };
  const disconnect = () =>
    setAsk({
      title: t("Disconnect {name}?", { name: c.title }),
      text: t("Earendel forgets the access to {name}: Arc can no longer read or change it until you connect it again.", { name: c.title }),
      action: t("Disconnect"),
      danger: true,
      go: () => void act(["disconnect"]),
    });
  const install = () => {
    if (c.needsProject) return setPicking(true);
    if (!c.desktop) return void act(["install"]);
    const plan = c.plan;
    if (plan) setAsk({ title: t("Install the {name} connector?", { name: c.title }), text: planText(plan), action: t("Install"), go: () => void act(["install"], { confirm: plan.token }) });
  };
  const installIn = async (project: string) => {
    setPicking(false);
    setBusy(true);
    const r = await hostSend("POST", connectorPath(c.id, "plan"), { project });
    setBusy(false);
    if (!r.ok) return fail(r.reason);
    const plan = parsePlan(r.value);
    if (!plan) return fail(t("The local module is not answering."));
    const name = str(obj(obj(r.value).project).name) ?? project.split("/").filter(Boolean).pop() ?? project;
    setAsk({ title: t("Add the Unity connector to “{name}”?", { name }), text: planText(plan), action: t("Install"), go: () => void act(["install"], { confirm: plan.token, project }) });
  };
  const uninstall = () =>
    setAsk({
      title: t("Uninstall the {name} connector?", { name: c.title }),
      text: c.needsProject
        ? t("Earendel removes the MCP for Unity line from the manifest of every project where it put it, and deletes the connector’s folder. Arc can no longer use Unity.")
        : t("Earendel asks {name} to remove the add-on and deletes the connector’s folder. Arc can no longer use {name}.", { name: c.title }),
      action: t("Uninstall"),
      danger: true,
      go: () => void act(["uninstall"]),
    });
  const saveToken = () => {
    const value = token.trim();
    if (!value) return;
    setToken("");
    void act(["token"], { token: value });
  };

  const tools = toolsText(c);
  const on = c.tools.filter((x) => x.on).length;
  return (
    <div ref={card} data-connector={c.id} className={cx("rounded-xl border bg-raised px-4 py-3.5", marked ? "border-accent ring-1 ring-accent" : "border-line")}>
      <div className="flex items-center gap-3">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <span className="text-[13.5px] font-semibold">{c.title}</span>
          <Badge tone={c.state === "connected" ? "accent" : "plain"}>{t(stateText(c.state))}</Badge>
        </div>
        <Switch label={c.title} checked={c.enabled} disabled={busy} onChange={(v) => void act([], { on: v })} />
      </div>
      <p className="mt-1 text-[12.5px] leading-snug text-muted">{c.detail}</p>
      {tools && <p className="mt-1.5 text-[12.5px] text-muted">{tools.map(say).join(", ")}</p>}
      {controls.after.length > 0 && <p className="mt-1.5 text-[12.5px] leading-snug whitespace-pre-line text-muted">{controls.after.map(say).join("\n")}</p>}
      {controls.token && (
        <div className="mt-2.5 flex flex-wrap items-center gap-2">
          <input
            type="password"
            value={token}
            aria-label={t("{name} token", { name: c.title })}
            placeholder={t("Paste the token here")}
            onChange={(e) => setToken(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && saveToken()}
            className="w-64 rounded-md border border-edge bg-raised px-2 py-1 font-mono text-[12px] placeholder:font-sans placeholder:text-faint focus-visible:outline-2 focus-visible:outline-accent"
          />
          <Button disabled={busy || !token.trim()} onClick={saveToken}>
            {t("Save token")}
          </Button>
          {controls.help && c.tokenHelp && (
            <Button variant="quiet" onClick={() => open(c.tokenHelp!)}>
              {t("Create a token")}
              <ExternalLink size={12} />
            </Button>
          )}
        </div>
      )}
      {controls.permission && (
        <div className="mt-3 flex items-center justify-between border-t border-line pt-2.5 text-[13px]">
          {t("Changes allowed without asking")}
          <Switch label={t("Changes allowed without asking")} checked={c.writesConfirmed} disabled={busy} onChange={(v) => void act(["writes"], { on: v })} />
        </div>
      )}
      {(controls.install || controls.connect || controls.disconnect || controls.uninstall) && (
        <div className="mt-3 flex flex-wrap gap-2">
          {controls.install && (
            <Button disabled={busy} onClick={install}>
              {busy ? t("Installing…") : say(controls.install)}
            </Button>
          )}
          {controls.connect && (
            <Button variant="primary" disabled={busy} onClick={() => void authorize()}>
              {say(controls.connect)}
            </Button>
          )}
          {controls.disconnect && (
            <Button disabled={busy} onClick={disconnect}>
              {t("Disconnect")}
            </Button>
          )}
          {controls.uninstall && (
            <Button disabled={busy} onClick={uninstall}>
              {t("Uninstall")}
            </Button>
          )}
        </div>
      )}
      {controls.tools && (
        <div className="mt-2.5">
          <button type="button" aria-expanded={choosing} onClick={() => setChoosing((x) => !x)} className="inline-flex items-center gap-1 text-[12.5px] font-medium text-accent focus-visible:outline-2 focus-visible:outline-accent">
            <ChevronRight size={13} className={cx("transition-transform", choosing && "rotate-90")} />
            {t("Tools Arc can use: {on} of {total}", { on, total: c.tools.length })}
          </button>
          {choosing && (
            <ul className="mt-1.5 space-y-1 pl-4">
              {c.tools.map((tool) => {
                const label = tool.write ? t("{name} · changes data", { name: tool.name }) : tool.name;
                return (
                  <li key={tool.name} title={tool.detail || undefined} className="flex items-center justify-between gap-3 text-[12.5px]">
                    <span className="truncate font-mono">{label}</span>
                    <Switch label={label} checked={tool.on} disabled={busy} onChange={(v) => void act(["tools", tool.name], { on: v })} />
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
      {c.reason && <p className="mt-2 text-[12.5px] text-warn">{c.reason}</p>}
      {ask && <ConfirmDialog title={ask.title} text={ask.text} action={ask.action} danger={ask.danger} onConfirm={ask.go} onClose={() => setAsk(null)} />}
      {picking && <UnityProjectPicker projects={c.projects} onChoose={(p) => void installIn(p)} onClose={() => setPicking(false)} />}
    </div>
  );
}

import { useState, type ReactNode } from "react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Notice } from "@/kit";
import { CLIENTS_PATH, clientDetail, clientTitle, parseClients, type Client } from "./clients";
import { Group, HostMissing, NeedsApp, Row, type Say } from "./controls";
import { useHostRead } from "./host";
import { COULD_NOT_ASK, shellCall } from "./shell";

/**
 * Settings › Connections › Apps that can use Arc (today's ConnectedAppsView): the list comes from the host;
 * allowing, refusing and revoking stay native (bridge `manageClient`: the app asks in its own sheet and
 * tells the host, which refuses them from any page).
 */
export function ConnectedApps() {
  const t = useT();
  const lang = useLang();
  // The shell asks about a new request itself every 5 s, as today's app did; the list follows at that pace.
  const read = useHostRead(CLIENTS_PATH, parseClients, { on: true, every: 5000 });
  const [say, setSay] = useState<Say>(null);
  const [busy, setBusy] = useState(false);
  // "Last used 3 days ago" counts from when the page opened, as today's list did from when it was drawn.
  const [now] = useState(() => Date.now());

  const manage = shellCall("manageClient");
  const act = async (action: "approve" | "revoke", c: Client, done?: string) => {
    if (!manage) return;
    setBusy(true);
    const changed = await manage(action, c.id, c.name).catch(() => null);
    setBusy(false);
    setSay(changed ? (done ? { text: done } : null) : { text: changed === null ? t(COULD_NOT_ASK) : t("Nothing changed.") });
    read.reload();
  };
  const row = (c: Client, actions: ReactNode) => {
    const d = clientDetail(c, now, lang);
    return (
      <Row key={c.id} title={clientTitle(c)} detail={t(d.text, d.vars)}>
        {actions}
      </Row>
    );
  };

  if (read.missing) return <HostMissing what={t("Connected apps")} />;
  if (read.error) return <Notice tone="warn">{t("Earendel is not answering: try again shortly.")}</Notice>;
  if (!read.data) return <p className="text-[13px] text-muted">{t("Loading…")}</p>;
  const { approved, pending } = read.data;
  return (
    <>
      <p className="text-[12.5px] leading-relaxed text-muted">{t("The apps and editors on this Mac that can use Arc on your behalf. Revoke one and it can no longer do so.")}</p>
      {say && <p role="status" className="text-[12.5px] text-muted">{say.text}</p>}
      {!approved.length && !pending.length && (
        <Group>
          <Row
            detail={t("No connected apps. To connect one, add Earendel to its configuration with the command earendel-host mcp (earendel-host acp for an editor): the first time, it will ask for your permission here.")}
          />
        </Group>
      )}
      {pending.length > 0 && (
        <Group title={t("Pending requests")}>
          {pending.map((c) =>
            row(
              c,
              manage ? (
                <>
                  <Button variant="primary" disabled={busy} onClick={() => void act("approve", c)}>
                    {t("Allow")}
                  </Button>
                  <Button disabled={busy} onClick={() => void act("revoke", c)}>
                    {t("Don’t allow")}
                  </Button>
                </>
              ) : (
                <NeedsApp />
              ),
            ),
          )}
        </Group>
      )}
      {approved.length > 0 && (
        <Group title={t("Connected apps")}>
          {approved.map((c) =>
            row(
              c,
              manage ? (
                <Button disabled={busy} onClick={() => void act("revoke", c, t("“{name}” has been revoked.", { name: c.name }))}>
                  {t("Revoke")}
                </Button>
              ) : (
                <NeedsApp />
              ),
            ),
          )}
        </Group>
      )}
    </>
  );
}

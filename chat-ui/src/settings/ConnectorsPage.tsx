import { useState, type ReactNode } from "react";
import { msg, useT } from "@/i18n/i18n";
import { Button, Notice } from "@/kit";
import { ConnectorCard } from "./ConnectorCard";
import { CONNECTORS_PATH, connectorPath, parseListing, replaceConnector, waitingApps, type Connector, type ConnectorPending, type ConnectorsListing } from "./connectors";
import { HostMissing, PageBody } from "./controls";
import { hostSend, useHostRead } from "./host";
import { openLink } from "./shell";

const SUMMARY = msg(
  "The services Arc can read from, in chats and projects. Each one is off until you connect it; credentials stay in the Mac’s Keychain and every change to a service asks for your confirmation first. For each service, choose the tools Arc can use: those that change data start off.",
);


/** The Connectors page as the sidebar shows it (`register.tsx` mounts it at `#/connectors` under the app's top bar). */
export function ConnectorsPage({ focus }: { focus?: string }) {
  const t = useT();
  return (
    <PageBody summary={t(SUMMARY)}>
      <Connectors focus={focus} />
    </PageBody>
  );
}

/**
 * The connectors themselves, also inside Settings › Connections. The list is read again every
 * five seconds while it is shown, as today, so a write waiting for a yes appears without a reload.
 */
export function Connectors({ focus, intro }: { focus?: string; intro?: boolean }) {
  const t = useT();
  const read = useHostRead(CONNECTORS_PATH, parseListing, { on: true, every: 5000 });
  // Rows the host answered after an action, drawn over the listing they were answered on.
  const [answered, setAnswered] = useState<{ on?: ConnectorsListing; rows: Connector[] }>({ rows: [] });
  const listing = read.data && (answered.on === read.data ? answered.rows.reduce(replaceConnector, read.data) : read.data);
  const onRow = (row: Connector) =>
    setAnswered((a) => ({ on: read.data, rows: [...(a.on === read.data ? a.rows.filter((r) => r.id !== row.id) : []), row] }));
  const answer = async (p: ConnectorPending, allow: boolean) => {
    await hostSend("POST", connectorPath("pending", p.id), { allow });
    read.reload();
  };
  const cards = (rows: Connector[]) => rows.map((c) => <ConnectorCard key={c.id} c={c} marked={c.id === focus} onRow={onRow} open={openLink} />);

  if (read.missing) return <HostMissing what={t("Connectors")} />;
  if (!listing) return read.error ? <Notice tone="warn">{t("The local module is not answering. Try again in a few seconds.")}</Notice> : <p className="text-[13px] text-muted">{t("Loading…")}</p>;
  const desktop = listing.connectors.filter((c) => c.desktop);
  const notes = waitingApps(listing).map((a) => t("{title} is installed. {later}", { title: a.version ? `${a.title} ${a.version}` : a.title, later: a.later ?? "" }).trim());
  return (
    <div className="space-y-6">
      {intro && <p className="text-[12.5px] leading-relaxed text-muted">{t(SUMMARY)}</p>}
      {listing.pending.length > 0 && (
        <Section title={t("Waiting for your confirmation")}>
          {listing.pending.map((p) => (
            <Pending key={p.id} p={p} onAnswer={(allow) => void answer(p, allow)} />
          ))}
        </Section>
      )}
      <Section title={t("Services")}>{cards(listing.connectors.filter((c) => !c.desktop))}</Section>
      <Section title={t("Apps on the Mac")}>
        {cards(desktop)}
        {(desktop.length || notes.length ? notes : [t("No apps to connect on this Mac. Arc can connect to Blender; Unity and Unreal Engine will follow.")]).map((n) => (
          <p key={n} className="px-1 text-[12.5px] text-muted">
            {n}
          </p>
        ))}
      </Section>
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h2 className="mb-2 px-1 text-[12.5px] font-semibold text-muted">{title}</h2>
      <div className="space-y-2">{children}</div>
    </section>
  );
}

/** A change Arc wants to make on a service, waiting for the person's yes. */
function Pending({ p, onAnswer }: { p: ConnectorPending; onAnswer: (allow: boolean) => void }) {
  const t = useT();
  const [sent, setSent] = useState(false);
  const reply = (allow: boolean) => {
    setSent(true);
    onAnswer(allow);
  };
  const text = t("Arc wants to use “{tool}” on {service}. It changes data on the service.", { tool: p.tool, service: p.connectorTitle });
  return (
    <div role="group" aria-label={text} className="flex items-center gap-4 rounded-xl border border-line bg-raised px-4 py-3">
      <div className="min-w-0 flex-1 text-[13px]">
        {text}
        {p.arguments && <div className="mt-1 truncate font-mono text-[12px] text-muted">{t("Data: {data}", { data: p.arguments })}</div>}
      </div>
      <Button variant="primary" disabled={sent} onClick={() => reply(true)}>
        {t("Allow")}
      </Button>
      <Button disabled={sent} onClick={() => reply(false)}>
        {t("Decline")}
      </Button>
    </div>
  );
}

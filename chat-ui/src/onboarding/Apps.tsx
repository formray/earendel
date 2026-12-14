import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, cx, Spinner } from "@/kit";
import type { Connector, OnboardingPorts } from "./ports";
import { suggested } from "./connectors";

/**
 * «Connect the apps you use» (OnboardingApps.swift): asks first; after a yes the Mac's app and tool names
 * (read by the shell, names only) suggest connectors; a tile opens that connector's flow in Settings.
 */
export function AppsStep({ ports, allowed, onAnswer, onConnected }: { ports: OnboardingPorts; allowed: boolean | null; onAnswer: (yes: boolean) => void; onConnected: (titles: string[]) => void }) {
  const t = useT();
  const [connectors, setConnectors] = useState<Connector[] | null | undefined>(undefined);
  const [found, setFound] = useState<{ apps: string[]; tools: string[] } | null>(null);
  const [query, setQuery] = useState("");

  useEffect(() => {
    if (allowed === null || !ports.connectors) return;
    let live = true;
    ports.connectors.list().then(
      (list) => {
        if (!live) return;
        setConnectors(list);
        onConnected(list.filter((c) => c.connected).map((c) => c.title));
      },
      () => live && setConnectors(null),
    );
    if (allowed && ports.scanMac) ports.scanMac().then((f) => live && setFound(f), () => live && setFound({ apps: [], tools: [] }));
    return () => {
      live = false;
    };
  }, [allowed, ports, onConnected]);

  if (allowed === null)
    return (
      <div className="flex flex-wrap justify-center gap-2">
        <Button variant="primary" onClick={() => onAnswer(true)}>
          {t("Yes, have a look")}
        </Button>
        <Button onClick={() => onAnswer(false)}>{t("No, show me everything")}</Button>
      </div>
    );
  if (connectors === undefined) return <Spinner className="appear-late mx-auto" />;
  if (connectors === null) return <p className="text-center text-[13px] text-muted">{t("The local module is not answering yet: you can connect apps later from Settings › Connections.")}</p>;

  const tips = allowed && found ? suggested(connectors, found) : [];
  const q = query.trim().toLowerCase();
  const matching = connectors.filter((c) => !q || c.title.toLowerCase().includes(q) || c.id.includes(q));
  const intro = !allowed
    ? t("I won’t look at anything. Here are all the services I can connect.")
    : found && !tips.length
      ? t("I found no apps to connect.")
      : found
        ? t("I looked at {apps} apps and {tools}; the names stay here.", { apps: found.apps.length, tools: t(found.tools.length === 1 ? "1 tool" : "{n} tools", { n: found.tools.length }) })
        : "";
  return (
    <div className="space-y-3">
      {intro && <p className="text-center text-[13px] text-muted">{intro}</p>}
      {allowed && !found && <Spinner className="appear-late mx-auto" />}
      {tips.length > 0 && <Tiles label={t("Suggested")} list={connectors.filter((c) => tips.includes(c.id))} onOpen={(id) => ports.connectors?.open(id)} />}
      <label className="flex items-center gap-2 rounded-md border border-edge bg-bg px-2.5 py-1.5">
        <Search size={14} className="text-faint" aria-hidden />
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Search for a service")} aria-label={t("Search for a service")} className="min-w-0 flex-1 bg-transparent text-[13px] outline-none" />
      </label>
      {matching.length ? <Tiles label={t("All")} list={matching} onOpen={(id) => ports.connectors?.open(id)} /> : <p className="text-center text-[13px] text-muted">{t("No service with this name.")}</p>}
    </div>
  );
}

function Tiles({ label, list, onOpen }: { label: string; list: Connector[]; onOpen: (id: string) => void }) {
  const t = useT();
  return (
    <div>
      <p className="mb-1.5 text-[11.5px] font-semibold tracking-wide text-faint uppercase">{label}</p>
      <ul aria-label={label} className="grid grid-cols-3 gap-2">
        {list.map((c) => (
          <li key={c.id}>
            <button
              type="button"
              aria-label={t("Connect {title}, {state}", { title: c.title, state: c.state_text || (c.connected ? t("connected") : t("not connected")) })}
              onClick={() => onOpen(c.id)}
              className={cx("w-full truncate rounded-lg border px-3 py-2 text-left text-[13px] hover:border-accent", c.connected ? "border-accent/60 bg-accent-soft" : "border-edge bg-raised")}
            >
              {c.title}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

import { msg } from "@/i18n/i18n";
import { arr, num, obj, str } from "./host";
import type { Words } from "./connectors";

// Settings › Connections › Apps that can use Arc (ConnectedApps.swift, ConnectedAppsView.swift): the MCP
// apps and ACP editors of this account, from `GET /earendel/clients` (external/clients.rs). Approved ones
// can be revoked; requests still waiting can be allowed or not. Times are the host's epoch seconds.

export const CLIENTS_PATH = "/clients";

export type Client = { id: string; name: string; kind: "acp" | "mcp"; code: string; created?: number; approved?: number; lastUsed?: number };
export type Clients = { approved: Client[]; pending: Client[] };

/** The approved clients, most recently used first, and the requests still waiting, oldest first. */
export function parseClients(v: unknown): Clients {
  const all = arr(obj(v).clients).flatMap((r) => {
    const o = obj(r);
    const [id, name] = [str(o.id), str(o.name)];
    return id && name ? [{ id, name, kind: str(o.kind) === "acp" ? ("acp" as const) : ("mcp" as const), code: str(o.code) ?? "", created: num(o.created), approved: num(o.approved), lastUsed: num(o.last_used) }] : [];
  });
  const recent = (c: Client) => c.lastUsed ?? c.approved ?? 0;
  return {
    approved: all.filter((c) => c.approved !== undefined).sort((a, b) => recent(b) - recent(a)),
    pending: all.filter((c) => c.approved === undefined).sort((a, b) => (a.created ?? 0) - (b.created ?? 0)),
  };
}

/** «Zed · editor (ACP)». */
export const clientTitle = (c: Client) => `${c.name} · ${c.kind === "acp" ? "editor (ACP)" : "app (MCP)"}`;

const day = (seconds: number, lang: string) => new Intl.DateTimeFormat(lang, { day: "numeric", month: "short", year: "numeric" }).format(seconds * 1000);

/** «last used 3 days ago», in whole units as the Mac's relative formatter says it. */
export function ago(seconds: number, now: number, lang: string) {
  const diff = seconds - now / 1000;
  const units: [Intl.RelativeTimeFormatUnit, number][] = [["year", 31536000], ["month", 2592000], ["week", 604800], ["day", 86400], ["hour", 3600], ["minute", 60]];
  const [unit, size] = units.find(([, s]) => Math.abs(diff) >= s) ?? ["second", 1];
  return new Intl.RelativeTimeFormat(lang, { numeric: "auto" }).format(Math.round(diff / size), unit);
}

/** What a row says under the name: its dates, or that it waits and with which code. */
export function clientDetail(c: Client, now: number, lang: string): Words {
  if (c.approved === undefined) {
    const since = c.created !== undefined ? day(c.created, lang) : undefined;
    if (since && c.code) return { text: msg("Waiting for your permission since {day} · code {code}"), vars: { day: since, code: c.code } };
    if (since) return { text: msg("Waiting for your permission since {day}"), vars: { day: since } };
    if (c.code) return { text: msg("Waiting for your permission · code {code}"), vars: { code: c.code } };
    return { text: msg("Waiting for your permission") };
  }
  return c.lastUsed !== undefined
    ? { text: msg("Connected on {day} · last used {when}"), vars: { day: day(c.approved, lang), when: ago(c.lastUsed, now, lang) } }
    : { text: msg("Connected on {day} · never used"), vars: { day: day(c.approved, lang) } };
}

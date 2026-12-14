import { msg } from "@/i18n/i18n";
import { arr, bool, num, obj, str } from "./host";

// The Connectors page (ConnectorsPage.swift): the services and Mac apps Arc can use, the writes waiting
// for the person's yes, and the apps found but not ready. Everything comes from `GET /earendel/connectors`
// (connectors.rs `listing`); each action posts to `/earendel/connectors/{id}/…` and the host answers the
// connector's new row. The page decides nothing the host has not said: these helpers only pick which
// controls today's row shows for a given row.

export const CONNECTORS_PATH = "/connectors";

export type ConnectorTool = { name: string; detail: string; write: boolean; on: boolean };
export type UnityProject = { path: string; name: string; editor: string };
export type ConnectorPlan = { steps: string[]; then: string[]; token: string };

export type Connector = {
  id: string;
  title: string;
  detail: string;
  auth: "oauth" | "token" | "none";
  tokenHelp?: string;
  enabled: boolean;
  state: string;
  reason?: string;
  writesConfirmed: boolean;
  toolsRead: number;
  toolsWrite: number;
  tools: ConnectorTool[];
  installable: boolean;
  installVersion?: string;
  desktop: boolean;
  plan?: ConnectorPlan;
  needsProject: boolean;
  projects: UnityProject[];
  installedProjects: string[];
};

export type ConnectorPending = { id: string; connectorTitle: string; tool: string; arguments: string };
export type DesktopApp = { id: string; title: string; installed: boolean; version?: string; ready: boolean; later?: string };
export type ConnectorsListing = { connectors: Connector[]; pending: ConnectorPending[]; apps: DesktopApp[] };

const strings = (v: unknown) => arr(v).flatMap((x) => str(x) ?? []);

function parseTool(v: unknown): ConnectorTool | null {
  const o = obj(v);
  const name = str(o.name);
  return name ? { name, detail: str(o.description) ?? "", write: bool(o.write) ?? true, on: bool(o.on) ?? false } : null;
}

export function parsePlan(v: unknown): ConnectorPlan | undefined {
  const o = obj(v);
  const steps = strings(o.steps);
  const token = str(o.token);
  return steps.length && token ? { steps, then: strings(o.then), token } : undefined;
}

function parseProject(v: unknown): UnityProject | null {
  const o = obj(v);
  const [path, name] = [str(o.path), str(o.name)];
  return path && name ? { path, name, editor: str(o.editor) ?? "" } : null;
}

export function parseConnector(v: unknown): Connector | null {
  const o = obj(v);
  const [id, title, detail, state] = [str(o.id), str(o.title), str(o.description), str(o.state)];
  if (!id || !title || detail === undefined || !state) return null;
  const auth = str(o.auth);
  return {
    id,
    title,
    detail,
    auth: auth === "token" || auth === "none" ? auth : "oauth",
    tokenHelp: str(o.token_help),
    enabled: bool(o.enabled) ?? false,
    state,
    reason: str(o.reason),
    writesConfirmed: bool(o.writes_confirmed) ?? false,
    toolsRead: num(o.tools_read) ?? 0,
    toolsWrite: num(o.tools_write) ?? 0,
    tools: arr(o.tools).flatMap((t) => parseTool(t) ?? []),
    installable: bool(o.installable) ?? false,
    installVersion: str(o.install_version),
    desktop: str(o.kind) === "desktop",
    plan: parsePlan(o.install_plan),
    needsProject: bool(o.needs_project) ?? false,
    projects: arr(o.projects).flatMap((p) => parseProject(p) ?? []),
    installedProjects: strings(o.installed_projects),
  };
}

export function parseListing(v: unknown): ConnectorsListing {
  const o = obj(v);
  return {
    connectors: arr(o.connectors).flatMap((c) => parseConnector(c) ?? []),
    pending: arr(o.pending).flatMap((p) => {
      const x = obj(p);
      const [id, tool] = [str(x.id), str(x.tool)];
      return id && tool ? [{ id, tool, connectorTitle: str(x.connector_title) ?? str(x.connector) ?? "", arguments: str(x.arguments) ?? "" }] : [];
    }),
    apps: arr(o.apps).flatMap((a) => {
      const x = obj(a);
      const [id, title] = [str(x.id), str(x.title)];
      return id && title ? [{ id, title, installed: bool(x.installed) ?? false, version: str(x.version), ready: bool(x.ready) ?? false, later: str(x.later) }] : [];
    }),
  };
}

/** The apps found on the Mac that are not ready yet: a note under «Apps on the Mac». */
export const waitingApps = (l: ConnectorsListing) => l.apps.filter((a) => a.installed && !a.ready);

/** The listing after one connector's action answered: the host's row replaces the old one. */
export const replaceConnector = (l: ConnectorsListing, row: Connector): ConnectorsListing => ({ ...l, connectors: l.connectors.map((c) => (c.id === row.id ? row : c)) });

export const STATE: Record<string, string> = { connected: msg("Connected"), needs_auth: msg("Not connected"), off: msg("Off") };
export const stateText = (state: string) => STATE[state] ?? msg("Not available");

/** Text with the values it needs, translated by the caller. */
export type Words = { text: string; vars?: Record<string, string | number> };

/** «3 read tools, 1 that changes data», only for a connected service that listed tools. */
export function toolsText(c: Connector): Words[] | null {
  if (c.state !== "connected" || c.toolsRead + c.toolsWrite === 0) return null;
  return [
    c.toolsRead === 1 ? { text: msg("1 read tool") } : { text: msg("{n} read tools"), vars: { n: c.toolsRead } },
    c.toolsWrite === 1 ? { text: msg("1 that changes data") } : { text: msg("{n} that change data"), vars: { n: c.toolsWrite } },
  ];
}

/** Which of today's controls a row shows (ConnectorRowView.show). */
export type RowControls = {
  token: boolean;
  help: boolean;
  connect?: Words;
  disconnect: boolean;
  permission: boolean;
  install?: Words;
  uninstall: boolean;
  /** The lines under the text: what to do next in the app. */
  after: Words[];
  tools: boolean;
};

export function rowControls(c: Connector): RowControls {
  const connect = c.enabled && c.auth === "oauth" && c.state !== "connected";
  const version = c.installVersion ? ` (v${c.installVersion})` : "";
  let install: Words | undefined;
  if (c.needsProject) install = c.installable ? { text: msg("Install in a Unity project{version}…"), vars: { version } } : { text: msg("Add to another project…") };
  else if (c.installable && (c.enabled || (c.desktop && c.plan)))
    install = c.installVersion ? { text: c.desktop ? msg("Install the connector (v{version})") : msg("Install the official server (v{version})"), vars: { version: c.installVersion } } : { text: msg("Install") };
  let after: Words[] = c.desktop && !c.installable && c.state !== "off" ? (c.plan?.then ?? []).map((text) => ({ text })) : [];
  if (c.needsProject && !c.installable) {
    const names = c.installedProjects.map((p) => p.split("/").filter(Boolean).pop() ?? p);
    after = [...(names.length ? [{ text: msg("In projects: {names}."), vars: { names: names.join(", ") } }] : []), { text: msg("In Unity: Window › MCP for Unity, transport “Stdio”, then start the bridge.") }];
  }
  return {
    token: c.enabled && c.auth === "token" && c.state === "needs_auth",
    help: c.tokenHelp?.startsWith("https://") ?? false,
    connect: connect ? { text: c.state === "unavailable" ? msg("Connect again") : msg("Connect") } : undefined,
    disconnect: !c.desktop && c.enabled && (c.state === "connected" || c.state === "unavailable") && !c.installable,
    permission: !c.desktop && c.state === "connected",
    install,
    uninstall: c.desktop && !c.installable,
    after,
    tools: c.state === "connected" && c.tools.length > 0,
  };
}

/** The path of one action on one connector; a tool's name is a path segment. */
export const connectorPath = (id: string, ...rest: string[]) => [CONNECTORS_PATH, ...[id, ...rest].map(encodeURIComponent)].join("/");

/** The host's own words for a refusal (`detail`), when it gave them. */
export const detailOf = (v: unknown) => str(obj(v).detail);

/** A link the page may open: https only, as today. */
export const safeLink = (v: unknown) => {
  const s = str(v);
  if (!s) return undefined;
  try {
    const u = new URL(s);
    return u.protocol === "https:" && u.host ? s : undefined;
  } catch {
    return undefined;
  }
};

/** A Unity project's name in the picker: «Game · Unity 6000.0.1f1». */
export const projectTitle = (p: UnityProject) => (p.editor ? `${p.name} · Unity ${p.editor}` : p.name);

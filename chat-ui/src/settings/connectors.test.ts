import { describe, expect, it } from "vitest";
import { connectorPath, parseConnector, parseListing, replaceConnector, rowControls, safeLink, stateText, toolsText, waitingApps, type Connector } from "./connectors";

// Rows shaped as connectors.rs `row` and `listing` answer them.
const github = {
  id: "github",
  title: "GitHub",
  description: "Issues and pull requests.",
  auth: "oauth",
  token_help: null,
  enabled: true,
  state: "connected",
  reason: null,
  writes_confirmed: false,
  tools_read: 3,
  tools_write: 1,
  tools: [
    { name: "list_issues", description: "Lists issues.", write: false, on: true },
    { name: "create_issue", description: "Opens an issue.", write: true, on: false },
    { description: "no name" },
  ],
  installable: false,
  install_version: null,
  kind: "service",
};
const blender = {
  id: "blender",
  title: "Blender",
  description: "Scenes and objects.",
  auth: "none",
  enabled: true,
  state: "connected",
  installable: false,
  install_version: "1.2.0",
  kind: "desktop",
  app: { path: "/Applications/Blender.app", version: "4.5" },
  install_plan: { steps: ["Copy the add-on"], then: ["In Blender: N panel › MCP, Connect."], token: "plan-1" },
};
const unity = { id: "unity", title: "Unity", description: "Projects.", state: "off", kind: "desktop", installable: true, install_version: "9.0", needs_project: true, projects: [{ path: "/u/Game", name: "Game", editor: "6000.0.1f1" }, { name: "no path" }], installed_projects: [] };

const row = (v: unknown) => parseConnector(v)!;

describe("connectors", () => {
  it("reads the listing: rows, writes waiting for a yes, apps not ready", () => {
    const l = parseListing({
      connectors: [github, blender, unity, { id: "x" }],
      pending: [{ id: "p1", connector: "github", connector_title: "GitHub", tool: "create_issue", arguments: "{\"title\":\"Bug\"}" }, { tool: "no id" }],
      apps: [{ id: "unreal", title: "Unreal Engine", installed: true, version: "5.4", ready: false, later: "Coming later." }, { id: "blender", title: "Blender", installed: true, ready: true }],
    });
    expect(l.connectors.map((c) => [c.id, c.desktop])).toEqual([["github", false], ["blender", true], ["unity", true]]);
    expect(l.pending).toEqual([{ id: "p1", tool: "create_issue", connectorTitle: "GitHub", arguments: "{\"title\":\"Bug\"}" }]);
    expect(waitingApps(l).map((a) => a.id)).toEqual(["unreal"]);
  });

  it("reads a row with today's defaults", () => {
    const c = row(github);
    expect(c.tools.map((t) => [t.name, t.write, t.on])).toEqual([["list_issues", false, true], ["create_issue", true, false]]);
    expect(row({ id: "a", title: "A", description: "", state: "off", tools: [{ name: "t" }] }).tools[0]).toEqual({ name: "t", detail: "", write: true, on: false });
    expect(row({ id: "a", title: "A", description: "", state: "off" }).auth).toBe("oauth");
    expect(row(blender).plan).toEqual({ steps: ["Copy the add-on"], then: ["In Blender: N panel › MCP, Connect."], token: "plan-1" });
    expect(row(unity).projects).toEqual([{ path: "/u/Game", name: "Game", editor: "6000.0.1f1" }]);
  });

  it("names the state and counts the tools of a connected service", () => {
    expect([stateText("connected"), stateText("needs_auth"), stateText("off"), stateText("unavailable")]).toEqual(["Connected", "Not connected", "Off", "Not available"]);
    expect(toolsText(row(github))).toEqual([{ text: "{n} read tools", vars: { n: 3 } }, { text: "1 that changes data" }]);
    expect(toolsText(row({ ...github, state: "off" }))).toBeNull();
  });

  it("shows today's controls for a connected service", () => {
    const c = rowControls(row(github));
    expect([c.connect, c.disconnect, c.permission, c.install, c.uninstall, c.tools, c.token]).toEqual([undefined, true, true, undefined, false, true, false]);
  });

  it("asks for a token, or to connect, or to connect again", () => {
    expect(rowControls(row({ ...github, auth: "token", state: "needs_auth", token_help: "https://github.com/settings/tokens" }))).toMatchObject({ token: true, help: true, connect: undefined });
    expect(rowControls(row({ ...github, state: "needs_auth" })).connect).toEqual({ text: "Connect" });
    expect(rowControls(row({ ...github, state: "unavailable" })).connect).toEqual({ text: "Connect again" });
    expect(rowControls(row({ ...github, enabled: false, state: "off" }))).toMatchObject({ connect: undefined, disconnect: false, permission: false });
  });

  it("offers the official server, then the desktop connector, then Unity per project", () => {
    expect(rowControls(row({ ...github, state: "needs_auth", installable: true, install_version: "0.5.1" })).install).toEqual({ text: "Install the official server (v{version})", vars: { version: "0.5.1" } });
    expect(rowControls(row({ ...blender, enabled: false, installable: true, state: "off" })).install).toEqual({ text: "Install the connector (v{version})", vars: { version: "1.2.0" } });
    const b = rowControls(row(blender));
    expect([b.install, b.uninstall, b.disconnect, b.permission]).toEqual([undefined, true, false, false]);
    expect(b.after).toEqual([{ text: "In Blender: N panel › MCP, Connect." }]);
    expect(rowControls(row(unity)).install).toEqual({ text: "Install in a Unity project{version}…", vars: { version: " (v9.0)" } });
    const u = rowControls(row({ ...unity, installable: false, state: "connected", installed_projects: ["/u/Game/", "/u/Other"] }));
    expect(u.install).toEqual({ text: "Add to another project…" });
    expect(u.after.map((w) => w.vars?.names ?? w.text)).toEqual(["Game, Other", "In Unity: Window › MCP for Unity, transport “Stdio”, then start the bridge."]);
  });

  it("puts the host's answer in place, builds paths, and opens only https links", () => {
    const l = parseListing({ connectors: [github, blender] });
    const off: Connector = { ...l.connectors[0]!, enabled: false };
    expect(replaceConnector(l, off).connectors[0]!.enabled).toBe(false);
    expect(connectorPath("github", "tools", "create/issue")).toBe("/connectors/github/tools/create%2Fissue");
    expect([safeLink("https://github.com/x"), safeLink("http://x.test"), safeLink("javascript:alert(1)"), safeLink(3)]).toEqual(["https://github.com/x", undefined, undefined, undefined]);
  });
});

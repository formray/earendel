import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseCapabilities } from "./capabilities";
import { CapabilitiesPage } from "./CapabilitiesPage";

// The host is replaced at its one seam: what the page reads and what it posts.
const host = vi.hoisted(() => ({ data: undefined as ReturnType<typeof parseCapabilities> | undefined, sent: [] as [string, string, unknown][], answers: new Map<string, unknown>() }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => ({ data: host.data, missing: false, loading: false, reload: vi.fn() }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    return { ok: true, value: host.answers.get(path) ?? {} };
  },
}));

// The «Regole del lavoro» group as capabilities.rs `tool` answers it in English (titles and
// descriptions from host/crates/i18n/src/en.rs): six families on by default, the brief and the small
// toolset off by default, every one with a switch.
const row = (id: string, title: string, description: string, state: "active" | "off", sw = true) => ({ id, title, description, where: "projects", internet: false, state, switch: sw });
const rules = [
  row("rule_host_notes", "Host notes", "Adds advice to the job: the turns left, checks already passed, a failure identical to the last one, a version already tried.", "active"),
  row("rule_edit_refusals", "Rewrite refusal", "Asks to change a file the project already had with apply_edit instead of rewriting it whole, and keeps the file of the example shown.", "active"),
  row("rule_plan_reminders", "Plan reminders", "Asks for a plan at the start and shows it again after three calls without an update.", "active"),
  row("rule_stop_rules", "Stop rules", "Refuses an identical call on unchanged files; delivers after eight turns without changes, or four idle turns once the checks passed.", "active"),
  row("rule_opening_cases", "Sentences from single cases", "In the instructions: compare every example character by character, a realistic sample, local time, leading zeros, “passing runs are enough”.", "active"),
  row("rule_rework", "One rework after delivery", "If the build or the tests fail at delivery, sends the work back to Arc once.", "active"),
  row("brief", "Brief before the job", "Before the job a separate call writes the brief of the request. Off by default since 0.5.0.", "off"),
  row("small_toolset", "Small toolset", "Offers the job only the essential tools; it finds the others with find_tools.", "off"),
];
const payload = (tools: unknown[]) => ({
  groups: [
    { title: "Agents", tools: [row("delegate", "Subagents", "Hands part of the job to a separate agent.", "active")] },
    { title: "Job rules", tools },
  ],
  models: [],
});

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.answers.clear();
});

const show = (tools: unknown[]) => {
  host.data = parseCapabilities(payload(tools));
  render(<CapabilitiesPage />);
};
/** The group's section (controls.tsx `Group`: a section with its title as a heading). */
const rulesGroup = () => screen.getByRole("heading", { name: "Job rules" }).closest("section")!;

describe("the Capabilities page's job rules", () => {
  it("draws the group with one switch per rule, on as the host says", () => {
    show(rules);
    expect(screen.getByRole("heading", { name: "Job rules" })).toBeTruthy();
    for (const r of rules) {
      const sw = screen.getByRole("switch", { name: r.title });
      expect(sw.getAttribute("aria-checked"), r.id).toBe(r.state === "active" ? "true" : "false");
      expect(screen.getByText(r.description)).toBeTruthy();
    }
    expect(within(rulesGroup()).getAllByRole("switch")).toHaveLength(8);
  });

  it("posts the flipped value for a rule and for a switch that is off by default, and draws the host's answer", async () => {
    host.answers.set("/capabilities/rule_stop_rules", { ...rules[3], state: "off" });
    host.answers.set("/capabilities/brief", { ...rules[6], state: "active" });
    show(rules);
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Stop rules" })));
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Brief before the job" })));
    expect(host.sent).toEqual([
      ["POST", "/capabilities/rule_stop_rules", { on: false }],
      ["POST", "/capabilities/brief", { on: true }],
    ]);
    expect(screen.getByRole("switch", { name: "Stop rules" }).getAttribute("aria-checked")).toBe("false");
    expect(screen.getByRole("switch", { name: "Brief before the job" }).getAttribute("aria-checked")).toBe("true");
  });

  it("a toggled switch follows a language change at once, keeping the state the host holds (rc.18 gate 2, bug 3)", async () => {
    host.answers.set("/capabilities/rule_stop_rules", { ...rules[3], state: "off" });
    host.data = parseCapabilities(payload(rules));
    const { rerender } = render(<CapabilitiesPage />);
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Stop rules" })));
    // The app's language changes: the page is read again, in Italian, with the switch off as the host keeps it.
    const italian = rules.map((r) => (r.id === "rule_stop_rules" ? { ...r, title: "Regole di arresto", description: "Rifiuta una chiamata identica.", state: "off" as const } : r));
    host.data = parseCapabilities(payload(italian));
    rerender(<CapabilitiesPage />);
    expect(screen.queryByRole("switch", { name: "Stop rules" })).toBeNull();
    expect(screen.getByRole("switch", { name: "Regole di arresto" }).getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText("Rifiuta una chiamata identica.")).toBeTruthy();
  });

  it("shows a rule the environment decides as its state, with no switch", () => {
    show([row("rule_host_notes", "Host notes", "Adds advice to the job.", "off", false), ...rules.slice(1)]);
    expect(screen.queryByRole("switch", { name: "Host notes" })).toBeNull();
    expect(within(rulesGroup()).getAllByRole("switch")).toHaveLength(7);
  });
});

// use_app's macOS permissions (founder 2026-12-10: Earendel is added to the lists by macOS's own dialog,
// never by hand): the row offers a button that has the app ask again and open System Settings.
describe("Capabilities: use_app's permissions", () => {
  const useApp = { id: "use_app", title: "Use the apps it builds", description: "…", where: "projects", internet: false, state: "active", switch: true };
  const setShell = (members: Record<string, unknown>) => ((window as { earendelShell?: unknown }).earendelShell = members);
  afterEach(() => delete (window as { earendelShell?: unknown }).earendelShell);

  it("with a permission missing, the button asks macOS again and the row shows what it allows after", async () => {
    let grants = { accessibility: false, screen_recording: false };
    const ask = vi.fn(async () => (grants = { accessibility: true, screen_recording: false }));
    setShell({ appPermissions: async () => grants, askAppPermissions: ask });
    host.data = parseCapabilities({ groups: [{ title: "Media", tools: [useApp] }], models: [] });
    render(<CapabilitiesPage />);
    const button = await screen.findByRole("button", { name: "Ask macOS for the permissions" });
    expect(screen.getByText(/Accessibility: not allowed · Screen Recording: not allowed/)).toBeTruthy();
    await act(async () => fireEvent.click(button));
    expect(ask).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/Accessibility: allowed · Screen Recording: not allowed/)).toBeTruthy();
  });

  it("with both allowed, or outside the app, there is no button", async () => {
    setShell({ appPermissions: async () => ({ accessibility: true, screen_recording: true }), askAppPermissions: vi.fn() });
    host.data = parseCapabilities({ groups: [{ title: "Media", tools: [useApp] }], models: [] });
    render(<CapabilitiesPage />);
    await act(async () => {});
    expect(screen.queryByRole("button", { name: "Ask macOS for the permissions" })).toBeNull();
    cleanup();
    delete (window as { earendelShell?: unknown }).earendelShell;
    render(<CapabilitiesPage />);
    await act(async () => {});
    expect(screen.queryByRole("button", { name: "Ask macOS for the permissions" })).toBeNull();
  });
});

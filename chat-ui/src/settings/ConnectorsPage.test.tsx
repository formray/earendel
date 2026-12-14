import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseListing } from "./connectors";
import { Connectors } from "./ConnectorsPage";

// The host is replaced at its one seam: what the page reads and what it posts.
const host = vi.hoisted(() => ({ data: undefined as ReturnType<typeof parseListing> | undefined, sent: [] as [string, string, unknown][], answers: new Map<string, unknown>(), reload: vi.fn() }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => ({ data: host.data, missing: false, loading: false, reload: host.reload }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    const a = host.answers.get(path);
    return a instanceof Error ? { ok: false, reason: a.message, missing: false } : { ok: true, value: a ?? {} };
  },
}));

const github = { id: "github", title: "GitHub", description: "Issues.", auth: "oauth", enabled: true, state: "connected", tools_read: 1, tools_write: 1, tools: [{ name: "create_issue", write: true, on: false }], kind: "service" };
const unity = { id: "unity", title: "Unity", description: "Projects.", auth: "none", enabled: true, state: "off", kind: "desktop", installable: true, install_version: "9.0", needs_project: true, projects: [{ path: "/u/Game", name: "Game" }] };

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.answers.clear();
  host.reload.mockClear();
});

/** The page over one listing, the same object on every render as the real hook gives. */
const show = (listing: unknown) => {
  host.data = parseListing(listing);
  render(<Connectors />);
};

describe("the Connectors page", () => {
  it("asks before disconnecting, then posts it", async () => {
    show({ connectors: [github] });
    fireEvent.click(screen.getByRole("button", { name: "Disconnect" }));
    expect(screen.getByText("Disconnect GitHub?")).toBeTruthy();
    expect(host.sent).toEqual([]);
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "Disconnect" }).at(-1)!));
    expect(host.sent).toEqual([["POST", "/connectors/github/disconnect", {}]]);
  });

  it("switches a tool and says the host's reason when it refuses", async () => {
    host.answers.set("/connectors/github/tools/create_issue", new Error("GitHub refused the change."));
    show({ connectors: [github] });
    fireEvent.click(screen.getByRole("button", { name: "Tools Arc can use: 0 of 1" }));
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "create_issue · changes data" })));
    expect(host.sent).toEqual([["POST", "/connectors/github/tools/create_issue", { on: true }]]);
    expect(screen.getByText("GitHub refused the change.")).toBeTruthy();
  });

  it("answers a write waiting for a yes and reads the list again", async () => {
    show({ connectors: [github], pending: [{ id: "p1", connector_title: "GitHub", tool: "create_issue", arguments: "{}" }] });
    expect(screen.getByText("Arc wants to use “create_issue” on GitHub. It changes data on the service.")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Allow" })));
    expect(host.sent).toEqual([["POST", "/connectors/pending/p1", { allow: true }]]);
    expect(host.reload).toHaveBeenCalled();
  });

  it("installs Unity in the chosen project after showing the host's plan", async () => {
    host.answers.set("/connectors/unity/plan", { steps: ["Copy the manifest"], then: ["Open Unity"], token: "t1", project: { name: "Game" } });
    show({ connectors: [unity] });
    fireEvent.click(screen.getByRole("button", { name: "Install in a Unity project (v9.0)…" }));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Continue" })));
    expect(screen.getByText("Add the Unity connector to “Game”?")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Install" })));
    expect(host.sent).toEqual([
      ["POST", "/connectors/unity/plan", { project: "/u/Game" }],
      ["POST", "/connectors/unity/install", { confirm: "t1", project: "/u/Game" }],
    ]);
  });

  it("says when no app on the Mac can be connected", () => {
    show({ connectors: [github] });
    expect(screen.getByText("No apps to connect on this Mac. Arc can connect to Blender; Unity and Unreal Engine will follow.")).toBeTruthy();
  });
});

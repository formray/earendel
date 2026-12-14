import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { hostPrefsInTest } from "../hostPrefsInTest";
import { pref, usePrefs } from "../prefs";
import { Workspace } from "./Workspace";

// Settings › Workspace keeps its choices in the host's /preferences (contract 1.21.0). The terminal's variables
// are saved when the field loses focus; the host checks them again and says why it refuses a line.

const field = () => screen.getByRole("textbox", { name: "Terminal variables" });
const write = async (text: string) => {
  await act(async () => fireEvent.focus(field()));
  await act(async () => fireEvent.change(field(), { target: { value: text } }));
  await act(async () => fireEvent.blur(field()));
};

beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
});
afterEach(cleanup);

describe("the terminal's variables", () => {
  it("show the host's, and are saved once, when the field loses focus", async () => {
    const host = await hostPrefsInTest({ EarendelTerminalEnv: "JAVA_HOME=/opt/java" });
    render(<Workspace sub={2} title="Terminal" />);
    expect(field()).toHaveProperty("value", "JAVA_HOME=/opt/java");
    await act(async () => fireEvent.change(field(), { target: { value: "JAVA_HOME=/opt/java\nLANG=en_US.UTF-8" } }));
    expect(host.sent).toEqual([]);
    await act(async () => fireEvent.blur(field()));
    expect(host.sent).toEqual([{ EarendelTerminalEnv: "JAVA_HOME=/opt/java\nLANG=en_US.UTF-8" }]);
    expect(pref("EarendelTerminalEnv")).toBe("JAVA_HOME=/opt/java\nLANG=en_US.UTF-8");
  });

  it("keep the text and say the host's reason when it refuses them", async () => {
    const host = await hostPrefsInTest({ EarendelTerminalEnv: "JAVA_HOME=/opt/java" });
    host.refuse = new ApiError(400, "invalid", "EarendelTerminalEnv line 1: FOO is not accepted here");
    render(<Workspace sub={2} title="Terminal" />);
    await write("FOO=1");
    expect(field()).toHaveProperty("value", "FOO=1");
    screen.getByText("Not saved: EarendelTerminalEnv line 1: FOO is not accepted here");
    expect(pref("EarendelTerminalEnv")).toBe("JAVA_HOME=/opt/java");
  });

  it("follow a change made elsewhere while the field is not being written", async () => {
    await hostPrefsInTest({ EarendelTerminalEnv: "A=1" });
    render(<Workspace sub={2} title="Terminal" />);
    await act(async () => usePrefs.setState({ values: { ...usePrefs.getState().values, EarendelTerminalEnv: "B=2" } }));
    expect(field()).toHaveProperty("value", "B=2");
  });
});

describe("the workspace's choices and the host", () => {
  it("are locked until the host has answered", () => {
    usePrefs.setState({ host: "waiting" });
    render(<Workspace sub={2} title="Terminal" />);
    expect(field().matches(":disabled")).toBe(true);
    expect(screen.getByRole("combobox", { name: "Terminal font" }).matches(":disabled")).toBe(false);
  });

  it("are not shown on a host that does not keep them, and that is said", async () => {
    usePrefs.setState({ host: "missing" });
    render(<Workspace sub={0} title="Folder" />);
    screen.getByText("Workspace: not reachable from this window yet");
    screen.getByText("Earendel’s host does not keep these choices yet. They will work when the host is updated; nothing has been changed.");
  });
});

// Settings › Workspace › Repository: the host walks the chosen folders (host-workspace's GET /workspace/repositories,
// the same walk as today's WorkspaceSettings.repositories); each one found is imported on the projects' own route.
describe("the repositories found", () => {
  type Answer = unknown | ApiError;
  const answers = new Map<string, Answer>();
  const calls: [string, string, unknown, Record<string, string> | undefined][] = [];
  const request = vi.fn(async (method: string, path: string, body?: unknown, headers?: Record<string, string>) => {
    calls.push([method, path, body, headers]);
    const a = answers.get(`${method} ${path}`);
    if (a instanceof ApiError) throw a;
    return a;
  });
  const found = (n: number, truncated = false) => ({
    roots: ["/Users/g/Code"],
    repositories: Array.from({ length: n }, (_, i) => ({ name: `repo${i}`, path: `/Users/g/Code/repo${i}` })),
    truncated,
  });
  const show = async (roots: string[] = ["/Users/g/Code"]) => {
    await hostPrefsInTest({ EarendelRepoRoots: roots });
    useStore.setState({ api: { ...useStore.getState().api, host: () => ({ request }) } as unknown as ChatApi });
    const view = render(<Workspace sub={1} title="Repository" />);
    await act(async () => {});
    return view;
  };

  beforeEach(() => {
    answers.clear();
    calls.length = 0;
  });

  it("asks for a folder while none is chosen", async () => {
    answers.set("GET /workspace/repositories", { roots: [], repositories: [], truncated: false });
    await show([]);
    screen.getByText("Add a folder to look for them.");
  });

  it("say how many, each with Import…", async () => {
    answers.set("GET /workspace/repositories", found(2));
    await show();
    screen.getByText("2 found.");
    screen.getByText("repo1");
    screen.getByText("/Users/g/Code/repo1");
    expect(screen.getAllByRole("button", { name: "Import…" })).toHaveLength(2);
  });

  it("say one, and none, as today", async () => {
    answers.set("GET /workspace/repositories", found(1));
    const { unmount } = await show();
    screen.getByText("1 found.");
    unmount();
    answers.set("GET /workspace/repositories", found(0));
    await show();
    screen.getByText("No git repositories in these folders.");
  });

  it("say in words that the search stops at 200", async () => {
    answers.set("GET /workspace/repositories", found(200, true));
    await show();
    screen.getByText("200 found. The search stops at 200: choose a narrower folder to see the others.");
  });

  it("are looked for again when the folders or the exclusions change", async () => {
    answers.set("GET /workspace/repositories", found(1));
    await show();
    await act(async () => usePrefs.setState({ values: { ...usePrefs.getState().values, EarendelRepoExcludes: ["node_modules"] } }));
    expect(calls.filter(([m, p]) => m === "GET" && p === "/workspace/repositories")).toHaveLength(2);
  });

  it("import one as an Arc project on the projects' route, and say what was copied", async () => {
    answers.set("GET /workspace/repositories", found(2));
    answers.set("POST /projects/import", { project_id: "p_0123456789abcdef", name: "repo1", file_count: 12, excluded_count: 3 });
    await show();
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "Import…" })[1]!));
    const post = calls.find(([m]) => m === "POST")!;
    expect(post.slice(0, 3)).toEqual(["POST", "/projects/import", { path: "/Users/g/Code/repo1" }]);
    expect(post[3]).toMatchObject({ "X-Earendel-Window": expect.any(String) });
    screen.getByText("Copy ready. Files copied: 12. Files excluded: 3. Original preserved.");
  });

  it("say why an import was refused", async () => {
    answers.set("GET /workspace/repositories", found(1));
    answers.set("POST /projects/import", new ApiError(0, "network", "Failed to fetch"));
    await show();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Import…" })));
    screen.getByText("Local runtime not reachable. Try again when Earendel is available.");
  });

  it("say plainly when the host cannot list them yet", async () => {
    answers.set("GET /workspace/repositories", new ApiError(404, "not_found", "not found"));
    await show();
    screen.getByText("The list of repositories: not reachable from this window yet");
  });
});

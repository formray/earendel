import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { ProjectsPage } from "./ProjectsPage";

const row = (id: string, name: string, kind = "web") => ({ project_id: id, name, file_count: 2, excluded_count: 1, kind });
const data = { data_id: "data-" + "a".repeat(32), generation: 1, original_sha256: "b".repeat(64), current: { user_version: 0, sha256: "c".repeat(64), tables: [{ name: "notes", row_count: 2 }] } };

type Answer = unknown | ((body: Record<string, unknown>) => unknown);
let routes: Record<string, Answer>;
let request: ReturnType<typeof vi.fn>;

function host(over: Record<string, Answer> = {}) {
  routes = {
    "GET /projects": { projects: [row("progetto-b", "zeta"), row("progetto-a", "alpha", "python")] },
    "GET /cloud/projects": { projects: [{ project: "progetto-a", folder: "/copies/progetto-a", cloud_consent: false }] },
    ...over,
  };
  request = vi.fn((method: string, path: string, body?: Record<string, unknown>) => {
    const answer = routes[`${method} ${path}`];
    if (answer === undefined) return new Promise(() => {});
    const value = typeof answer === "function" ? (answer as (b: Record<string, unknown>) => unknown)(body ?? {}) : answer;
    return value instanceof Error ? Promise.reject(value) : Promise.resolve(value);
  });
  useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
}

const draw = () =>
  render(
    <Tooltip.Provider>
      <ProjectsPage />
    </Tooltip.Provider>,
  );
/** The bodies POSTed to `path`. */
const sent = (path: string) => request.mock.calls.filter((c) => c[0] === "POST" && c[1] === path).map((c) => c[2] as unknown);
const status = () => screen.getByRole("status");
/** The button once the page lets it be pressed: every action waits for the first list. */
async function enabled(name: string) {
  const button = await screen.findByRole("button", { name });
  await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(false));
  return button;
}

describe("Projects page (DeveloperWindow.swift)", () => {
  beforeEach(() => {
    host();
    window.earendelShell = undefined;
    useStore.setState({ settings: undefined });
  });
  afterEach(cleanup);

  it("lists the working copies by name, the first selected, with its details and an example request", async () => {
    draw();
    expect(await screen.findByText(/^progetto-a · Files copied: 2 · Files excluded: 1/)).toBeTruthy();
    expect(screen.getByText(/Change the Python program of the project called progetto-a/)).toBeTruthy();
    expect(status().textContent).toBe("Local projects updated.");
    const picker = screen.getByRole("combobox", { name: "Working project" });
    expect(picker.textContent).toContain("alpha · progetto-a");
  });

  it("says there is no copy yet, and a list it cannot trust", async () => {
    host({ "GET /projects": { projects: [] } });
    draw();
    await waitFor(() => expect(status().textContent).toBe("No working copy. Import a Frontend or Backend folder."));
    expect(screen.getByText("No project selected. Import a local folder or ask Arc to create one in the chat.")).toBeTruthy();
    cleanup();
    host({ "GET /projects": { projects: [{ project_id: "x" }] } });
    draw();
    await waitFor(() => expect(status().textContent).toBe("Invalid project list. Try again."));
  });

  it("copies the project's name for the chat", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.assign(navigator, { clipboard: { writeText } });
    draw();
    fireEvent.click(await enabled("Copy name for the chat"));
    await waitFor(() => expect(status().textContent).toBe("Name copied: progetto-a. Paste it into your request in the chat."));
    expect(writeText).toHaveBeenCalledWith("progetto-a");
  });

  it("imports a folder chosen in the shell's panel, selects the copy and names what it left out", async () => {
    const pickFiles = vi.fn(() => Promise.resolve(["/Users/me/site"]));
    window.earendelShell = { pickFiles } as unknown as typeof window.earendelShell;
    useStore.setState({ settings: { person: { projects_folder: "/Users/me/Projects" } } as never });
    host({
      "POST /projects/import": { project_id: "progetto-c", name: "site", file_count: 4, excluded_count: 1, excluded: [{ path: ".env", reason: "secret" }] },
    });
    draw();
    fireEvent.click(await enabled("Import folder…"));
    await waitFor(() =>
      expect(status().textContent).toBe("Copy ready. Files copied: 4. Files excluded: 1. Original preserved. Left out: private files (.env, keys, credentials): .env."),
    );
    expect(pickFiles).toHaveBeenCalledWith(expect.objectContaining({ directory: true, start: "/Users/me/Projects" }));
    expect(sent("/projects/import")).toEqual([{ path: "/Users/me/site" }]);
    expect(screen.getByRole("combobox", { name: "Working project" }).textContent).toContain("site · progetto-c");
  });

  it("says why Import needs the app in a plain browser tab", async () => {
    draw();
    const button = await screen.findByRole("button", { name: "Import folder…" });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Choosing a folder needs the Earendel app.")).toBeTruthy();
  });

  it("says a refusal in plain words", async () => {
    window.earendelShell = { pickFiles: () => Promise.resolve(["/"]) } as unknown as typeof window.earendelShell;
    host({ "POST /projects/import": new ApiError(400, "http_400", "", { reason: "not_a_project_folder" }) });
    draw();
    fireEvent.click(await enabled("Import folder…"));
    await waitFor(() => expect(status().textContent).toMatch(/^This folder holds far more than one project/));
  });

  it("shows the recipe and saves the edited commands", async () => {
    host({
      "POST /projects/recipe": { project_id: "progetto-a", recipe: { commands: { test: { line: "pytest" } } }, text: "# Project recipe" },
      "POST /projects/recipe/edit": { project_id: "progetto-a" },
    });
    draw();
    fireEvent.click(await enabled("Recipe…"));
    const dialog = await screen.findByRole("dialog", { name: "Recipe for alpha" });
    expect(within(dialog).getByText("# Project recipe")).toBeTruthy();
    expect((within(dialog).getByRole("textbox", { name: "Command Test" }) as HTMLInputElement).value).toBe("pytest");
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Command Build" }), { target: { value: "make" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(status().textContent).toBe("Recipe saved. The next requests on this project use these commands."));
    expect(sent("/projects/recipe/edit")).toEqual([{ project_id: "progetto-a", commands: { build: "make", test: "pytest", run: "" } }]);
  });

  it("copies a static analysis request, at most 4096 bytes", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.assign(navigator, { clipboard: { writeText } });
    draw();
    fireEvent.click(await enabled("Analyze statically…"));
    const dialog = await screen.findByRole("dialog", { name: "Which feature do you want to analyze?" });
    fireEvent.change(within(dialog).getByRole("textbox", { name: "Question for the static analysis" }), { target: { value: "How is login checked?" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy request" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("Statically analyze the project progetto-a: How is login checked?"));
    expect(status().textContent).toBe("Static request copied. Paste it and send it in the chat to analyze progetto-a.");
  });

  it("asks before letting a cloud model work on the project, then saves the consent", async () => {
    host({ "POST /cloud/projects": (b: Record<string, unknown>) => ({ project: b.project, cloud_consent: b.allow }) });
    draw();
    fireEvent.click(await enabled("Allow the cloud…"));
    const ask = await screen.findByRole("alertdialog", { name: "Let a cloud model work on this project?" });
    expect(ask.textContent).toContain("/copies/progetto-a");
    fireEvent.click(within(ask).getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(status().textContent).toBe("Consent given: a cloud model chosen in chat may work on /copies/progetto-a."));
    fireEvent.click(screen.getByRole("button", { name: "Withdraw cloud consent" }));
    await waitFor(() => expect(status().textContent).toBe("Consent withdrawn: this project stays on the Mac."));
    expect(sent("/cloud/projects")).toEqual([{ project: "progetto-a", allow: true }, { project: "progetto-a", allow: false }]);
  });

  it("reads the data state; Restore needs a selected SQLite copy", async () => {
    host({ "POST /projects/data/inspect": { project_id: "progetto-a", selected_data: data } });
    draw();
    const restore = await screen.findByRole("button", { name: "Restore previous version" });
    expect((restore as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Data state" }));
    await waitFor(() => expect(status().textContent).toBe("Data state updated. SQLite · version 0 · 1 table · generation 1 · notes: 2 rows"));
    expect((restore as HTMLButtonElement).disabled).toBe(false);
  });

  it("opens the project's last job for undo", async () => {
    host({ "POST /projects/review": { project_id: "progetto-a", job_id: null, files: [], history: [], redo: null } });
    draw();
    fireEvent.click(await enabled("Undo this job…"));
    await waitFor(() => expect(sent("/projects/review")).toEqual([{ project_id: "progetto-a" }]));
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });
});

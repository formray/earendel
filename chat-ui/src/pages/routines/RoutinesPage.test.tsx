import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { currentRoute } from "@/state/route";
import { PageView } from "../PageView";
import { choose, fakeHost, renderPage } from "../testing";
import type { Routine, RoutineList } from "./api";
import { FIRST_TRIES, RETRY_MS, WATCH_MS } from "./RoutinesPage";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  location.hash = "";
});

const routine = (over: Partial<Routine> = {}): Routine => ({
  id: "r1",
  name: "Tests every morning",
  request: "Run the project’s tests.",
  project_id: "p1",
  schedule: { kind: "weekdays", time: "08:00" },
  schedule_text: "Monday to Friday at 08:00",
  enabled: true,
  history: [],
  ...over,
});

/** A host keeping routines in RAM, answering as routines/http.rs does. */
function routinesHost(start: Partial<RoutineList> = {}) {
  const state: RoutineList = { routines: [], ...start };
  const bodies: Record<string, unknown> = {};
  const calls = fakeHost((method, path, body) => {
    const b = body as Record<string, unknown> | undefined;
    if (b) bodies[path] = b;
    // The composer's list names each project by its folder (C3, 2026-12-09); the full list's names are
    // the Projects page's («Arc · date · first files»), never shown here.
    if (path === "/earendel/projects/choices") return [200, { projects: [{ project_id: "p1", name: "site" }, { project_id: "p2", name: "games" }] }];
    if (path === "/earendel/projects") return [200, { projects: [{ project_id: "p1", name: "Arc · 2026-12-08 04:25 · today.html" }, { project_id: "p2", name: "Arc · 2026-12-08 05:00 · game.js" }] }];
    if (method === "GET" && path === "/earendel/routines") return [200, state];
    if (path === "/earendel/routines/parse") return [200, { schedule_text: "Every day at 09:00", next_run: null }];
    if (path === "/earendel/routines/create") {
      if (!b!.name) return [400, { reason: "invalid_routine_name" }];
      const made = routine({ id: "new", name: String(b!.name), request: String(b!.request), project_id: String(b!.project_id) });
      state.routines = [...state.routines, made];
      return [200, { routine: made }];
    }
    if (path === "/earendel/routines/pause") return (state.routines = state.routines.map((r) => (r.id === b!.id ? { ...r, enabled: !b!.paused } : r))), [200, {}];
    if (path === "/earendel/routines/delete") return (state.routines = state.routines.filter((r) => r.id !== b!.id)), [200, {}];
    if (path === "/earendel/routines/run") return [409, { reason: "routine_missing" }];
    return undefined;
  });
  return { state, calls, bodies };
}

const open = () => renderPage(<PageView name="routines" />);

describe("Routines page", () => {
  it("says it is loading, never «No routines», until the host answers", async () => {
    routinesHost({ routines: [routine()] });
    open();
    expect(screen.getByText("Loading the routines…")).toBeTruthy();
    expect(screen.queryByText("No routines")).toBeNull();
    const card = await screen.findByRole("listitem", { name: "Tests every morning" });
    expect(within(card).getByText("Monday to Friday at 08:00 · site")).toBeTruthy();
    expect(within(card).getByText("It has not run yet.")).toBeTruthy();
  });

  it("asks again by itself before the first list, at most five times", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let refuse = FIRST_TRIES;
    const calls = fakeHost((_m, path) => (path === "/earendel/routines" ? (refuse-- > 0 ? [403, {}] : [200, { routines: [] }]) : undefined));
    open();
    expect(await screen.findByText("Earendel refused the request. Reload the window and try again.")).toBeTruthy();
    for (let i = 0; i < FIRST_TRIES; i++) await act(() => vi.advanceTimersByTimeAsync(RETRY_MS));
    expect(await screen.findByText("No routines")).toBeTruthy();
    // As today (RoutinesView.swift: hidden only while editing), the title line offers it on the empty page too.
    expect(screen.getByRole("button", { name: "New routine" })).toBeTruthy();
    expect(calls.filter((c) => c === "GET /earendel/routines")).toHaveLength(FIRST_TRIES + 1);
  });

  it("follows a run under way every five seconds until it ends", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { state, calls } = routinesHost({ routines: [routine()], running: "r1" });
    open();
    const card = await screen.findByRole("listitem", { name: "Tests every morning" });
    expect(within(card).getByText("Running now")).toBeTruthy();
    expect((within(card).getByRole("button", { name: "Run now" }) as HTMLButtonElement).disabled).toBe(true);
    state.running = null;
    state.routines = [routine({ last_run: { due: Date.now() / 1000, started: Date.now() / 1000, outcome: "delivered" }, history: [{ due: 1, outcome: "delivered", session_id: "c9" }] })];
    await act(() => vi.advanceTimersByTimeAsync(WATCH_MS));
    expect(await within(card).findByText(/^Last: Delivered · today at /)).toBeTruthy();
    const lists = calls.filter((c) => c === "GET /earendel/routines").length;
    await act(() => vi.advanceTimersByTimeAsync(WATCH_MS * 3));
    expect(calls.filter((c) => c === "GET /earendel/routines").length).toBe(lists);
  });

  it("opens the chat a past run made from its history", async () => {
    routinesHost({ routines: [routine({ history: [{ due: 1, started: 1, outcome: "answered", session_id: "c9" }] })] });
    open();
    const card = await screen.findByRole("listitem", { name: "Tests every morning" });
    fireEvent.click(within(card).getByRole("button", { name: "History (1)" }));
    fireEvent.click(within(within(card).getByRole("list", { name: "History" })).getByRole("button"));
    expect(currentRoute()).toBe("c9");
  });

  it("creates a routine from a template on the chosen project and shows it at once", async () => {
    const { bodies } = routinesHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Create the first routine" }));
    const dialog = screen.getByRole("dialog", { name: "New routine" });
    fireEvent.pointerDown(within(dialog).getByRole("button", { name: "Start from a template" }), { button: 0, ctrlKey: false });
    fireEvent.click(screen.getByRole("menuitem", { name: "Notify if test results change" }));
    expect((within(dialog).getByLabelText("Check command") as HTMLInputElement).value).toBe("python3 -m unittest");
    expect((within(dialog).getByLabelText("Every (hours)") as HTMLInputElement).value).toBe("2");
    choose("Project", "games", dialog);
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("listitem", { name: "Notify if test results change" })).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(bodies["/earendel/routines/create"]).toMatchObject({ project_id: "p2", schedule: { kind: "hours", hours: 2 }, monitor_command: "python3 -m unittest" });
  });

  it("refuses a time that is not one, and shows the host's reason for the rest", async () => {
    const { calls } = routinesHost();
    open();
    fireEvent.click(await screen.findByRole("button", { name: "Create the first routine" }));
    const dialog = screen.getByRole("dialog", { name: "New routine" });
    fireEvent.change(within(dialog).getByLabelText("Time"), { target: { value: "25:00" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByRole("alert").textContent).toBe("The time is not valid.");
    expect(calls).not.toContain("POST /earendel/routines/create");
    fireEvent.change(within(dialog).getByLabelText("Time"), { target: { value: "9.30" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByText("Write a name (at most 80 characters).")).toBeTruthy();
  });

  it("keeps the project of a routine being edited", async () => {
    routinesHost({ routines: [routine()] });
    open();
    fireEvent.click(within(await screen.findByRole("listitem", { name: "Tests every morning" })).getByRole("button", { name: "Edit" }));
    const dialog = screen.getByRole("dialog", { name: "Edit routine" });
    expect((within(dialog).getByRole("combobox", { name: "Project" }) as HTMLButtonElement).disabled).toBe(true);
    expect(within(dialog).queryByRole("button", { name: "Start from a template" })).toBeNull();
    expect((within(dialog).getByLabelText("Time") as HTMLInputElement).value).toBe("08:00");
  });

  it("pauses and resumes, says why an action was refused, and deletes after asking", async () => {
    routinesHost({ routines: [routine()] });
    open();
    const card = await screen.findByRole("listitem", { name: "Tests every morning" });
    fireEvent.click(within(card).getByRole("button", { name: "Pause" }));
    expect(await within(card).findByText("Paused")).toBeTruthy();
    expect(within(card).getByRole("button", { name: "Resume" })).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "Run now" }));
    expect(await screen.findByText("The routine no longer exists.")).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "Delete" }));
    const ask = screen.getByRole("alertdialog");
    expect(ask.textContent).toContain("Chats it already ran stay in the sidebar.");
    fireEvent.click(within(ask).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.getByText("No routines")).toBeTruthy());
  });

  it("names damaged files and the pause invitation", async () => {
    routinesHost({ routines: [routine({ suggest_pause: true, failures_in_row: 3, monitor: { command: "ls -lR" } })], damaged: ["p3"] });
    open();
    expect(await screen.findByText("The routines of 1 project cannot be read: the file is damaged.")).toBeTruthy();
    expect(screen.getByText("It failed 3 times in a row: do you want to pause it?")).toBeTruthy();
    expect(screen.getByText("Checks: ls -lR")).toBeTruthy();
  });

  it("says the host has no routines yet when the route is missing", async () => {
    fakeHost(() => [404, { error: { code: "not_found", message: "no such route" } }]);
    open();
    expect(await screen.findByText("This version of Earendel does not have routines yet.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "New routine" })).toBeNull();
  });
});

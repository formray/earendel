import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import type { JobCommand } from "@/contract";
import { fakeHost, renderPage } from "../testing";
import { job } from "./fixtures";
import { JobList } from "./JobList";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const NOW = Date.UTC(2026, 11, 4, 9, 2, 0);
const cmd = (over: Partial<JobCommand>): JobCommand => ({ call_id: "c", command: "", timed_out: false, cancelled: false, running: false, ...over });

const running = job({ id: "j-run", status: "running", finished_at: null, steps: [{ seq: 1, at: 0, kind: "command", title: "Running the tests", status: "running" }] });
const done = job({ id: "j-done", conversation_id: "chat-1", started_at: Date.UTC(2026, 11, 4, 8, 0, 0), finished_at: Date.UTC(2026, 11, 4, 8, 1, 0) });

/** One chat's list, compact, as the side panel and the terminal's tab show it. */
const panel = (props: Partial<Parameters<typeof JobList>[0]> = {}) =>
  renderPage(<JobList jobs={[done, running]} now={NOW} heading={(j) => (j.id === "j-run" ? "Make a todo app" : "Add a footer")} density="compact" commands="all" {...props} />);

describe("the shared job list (side panel, Arc's commands, the activity page)", () => {
  it("translates only the known host restart in a job's own error", () => {
    fakeHost(() => [200, { job_id: "x", commands: [] }]);
    const failed = job({ status: "failed", error: "Earendel restarted while this answer was being written." });
    renderPage(<JobList jobs={[failed, { ...failed, id: "other", error: "History" }]} now={NOW} heading={j => j.id} />, "it");
    expect(screen.getByText("Earendel si è riavviato mentre Arc scriveva questa risposta.")).toBeTruthy();
    expect(screen.getByText("History")).toBeTruthy();
  });

  it("puts running work first, headed by the caller's words, with no Open the chat when not asked", () => {
    fakeHost(() => [200, { job_id: "x", commands: [] }]);
    panel();
    const cards = screen.getAllByRole("group");
    expect(cards.map((c) => c.getAttribute("aria-label")?.split(".")[0])).toEqual(["Make a todo app", "Add a footer"]);
    expect(screen.queryByRole("button", { name: "Open the chat" })).toBeNull();
  });

  it("Stop emits the job and asks nothing itself: the caller confirms", () => {
    fakeHost(() => [200, { job_id: "x", commands: [] }]);
    const onStop = vi.fn();
    panel({ onStop });
    fireEvent.click(screen.getByRole("button", { name: "Stop Make a todo app" }));
    expect(onStop).toHaveBeenCalledWith(running);
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("compact: a running job is open, a finished one opens on request", () => {
    fakeHost(() => [200, { job_id: "x", commands: [] }]);
    panel();
    expect(screen.getByText("Running the tests")).toBeTruthy();
    const finished = screen.getByRole("button", { name: "Show the steps of: Add a footer" });
    expect(finished.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(finished);
    expect(finished.getAttribute("aria-expanded")).toBe("true");
  });

  it("lists every command Arc ran with its exit, and loads a command's saved output on request", async () => {
    const calls = fakeHost((_m, p) => {
      if (p === "/jobs/j-run/commands")
        return [
          200,
          {
            job_id: "j-run",
            commands: [
              cmd({ call_id: "a", command: "npm install", exit_code: 0, output_id: "o1" }),
              cmd({ call_id: "b", command: "npm test", exit_code: 1, output_id: "o2" }),
              cmd({ call_id: "c", command: "", profile: "node", path: "package.json", exit_code: 0 }),
              cmd({ call_id: "d", command: "npm run build", timed_out: true }),
              cmd({ call_id: "e", command: "npm run dev", running: true }),
            ],
          },
        ];
      if (p.startsWith("/jobs/j-run/commands/o2/output")) return [200, { output_id: "o2", text: "$ npm test\n1 failing\n[exit 1]", size: 900000, truncated: true }];
      return [200, { job_id: "x", commands: [] }];
    });
    panel({ jobs: [running] });
    const list = await screen.findByRole("list", { name: "Arc’s commands" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual([
      expect.stringContaining("npm install"),
      expect.stringContaining("Exit 1"),
      expect.stringContaining("Host check: node · package.json"),
      expect.stringContaining("Timed out"),
      expect.stringContaining("Running"),
    ]);
    fireEvent.click(within(rows[1]!).getByRole("button", { name: "Show the output of: npm test" }));
    expect((await within(list).findByText(/1 failing/)).textContent).toContain("[exit 1]");
    expect(within(list).getByText("Only the last part of a long output is shown.")).toBeTruthy();
    expect(calls).toContain("GET /jobs/j-run/commands/o2/output?tail=16384");
    // No output saved: nothing to open.
    expect(within(rows[3]!).queryByRole("button")).toBeNull();
  });

  it("keeps a stop distinct from an error and gives explicit reasons priority", async () => {
    const commands = [
      cmd({ call_id: "a", command: "node --test", exit_code: -9 }),
      cmd({ call_id: "b", command: "sleep 50", exit_code: -9, cancelled: true }),
      cmd({ call_id: "c", command: "npm test", exit_code: -9, timed_out: true }),
    ];
    fakeHost(() => [200, { job_id: "j-run", commands }]);
    panel({ jobs: [running] });
    const list = await screen.findByRole("list", { name: "Arc’s commands" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual(["node --test · No normal exit (status -9)", "sleep 50 · Stopped", "npm test · Timed out"]);
    expect(rows[0]!.querySelector(".text-bad")).toBeNull();
    expect(rows[2]!.querySelector(".text-bad")).toBeTruthy();
  });

  it("a host without the commands keeps the delivery's commands, as today's page shows them", async () => {
    fakeHost(() => [503, { error: { code: "unavailable", message: "" } }]);
    const delivered = job({ id: "j-old", delivery: { summary: "", files: [], commands: [{ command: "python3 -m unittest", exit_code: 0, output_tail: "OK" }], checks: [] } });
    panel({ jobs: [delivered], density: "regular" });
    await waitFor(() => expect(screen.queryByRole("list", { name: "Arc’s commands" })).toBeNull());
    expect(screen.getByRole("button", { name: /Show the command of:/ })).toBeTruthy();
  });
});

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost, renderPage } from "../testing";
import { job } from "./fixtures";
import { JobCard, JobList } from "./JobList";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const trace = (model: string | null, events: unknown[] = []) => ({
  ok: true, symptom: "", case: { status: "stopped", model, requested: "Auto", duration_ms: 2055, events },
});
const preview = trace("Chat model", [
  { kind: "job", name: "First worker", at_ms: 0, duration_ms: 500, outcome: "delivered" },
  { kind: "job", name: "Second worker", at_ms: 550, duration_ms: 1400, outcome: "stopped" },
  { kind: "write", name: "apply_edit", at_ms: 625, duration_ms: 13, outcome: "edit_source_missing", arguments: "private" },
  { kind: "tool", name: "query_table", at_ms: 806, outcome: "unknown" },
  { kind: "command", at_ms: 1500, outcome: null },
  { kind: "check", at_ms: 1810, outcome: "unrecognized" },
  { kind: "finish", at_ms: 2055, outcome: "stopped" },
]);
const card = (message_id: string) => <JobCard job={job({ message_id, status: "stopped" })} heading="Example" now={0} />;
const toggle = () => fireEvent.click(screen.getByRole("button", { name: "Action log" }));
const refresh = () => fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

describe("the local action log on each job card", () => {
  it("only requests this message on demand and shows interrupted work, missing results and job models", async () => {
    const bodies: unknown[] = [];
    const calls = fakeHost((_method, _path, body) => {
      bodies.push(body);
      return [200, preview];
    });
    renderPage(card("msg-a"));
    expect(calls).toEqual([]);
    toggle();
    expect(await screen.findByText("Events shown · 7/7")).toBeTruthy();
    expect(screen.getByText(/may include several jobs/)).toBeTruthy();
    expect(screen.getByText(/Chat model$/)).toBeTruthy();
    expect(screen.getByText("Model in job log · First worker")).toBeTruthy();
    expect(screen.getByText("Model in job log · Second worker")).toBeTruthy();
    expect(screen.getByText("Text to replace not found").className).toContain("text-bad");
    expect(screen.getByText(/\b625 ms/)).toBeTruthy();
    expect(screen.getByText(/\b13 ms/)).toBeTruthy();
    expect(document.body.textContent).not.toContain("private");
    fireEvent.click(screen.getByRole("checkbox", { name: "Problems only" }));
    expect(screen.getByText("Events shown · 6/7")).toBeTruthy();
    expect(screen.queryByText(/First worker/)).toBeNull();
    expect(screen.getByText("query_table")).toBeTruthy();
    expect(screen.getAllByText("Not recorded").length).toBeGreaterThanOrEqual(3);
    toggle();
    expect(screen.queryByText("query_table")).toBeNull();
    expect(calls).toEqual(["POST /earendel/diagnostics/preview"]);
    expect(bodies).toEqual([{ id: "msg-a", symptom: "" }]);
  });

  it("shows a local error for unreadable data and retries only on a manual refresh", async () => {
    const replies: [number, unknown][] = [[404, {}], [200, trace(null, [{ kind: "invalid" }])], [200, trace(null)], [200, trace(null, [{ kind: "tool", outcome: "ok" }])]];
    const calls = fakeHost(() => replies.shift());
    renderPage(card("msg-b"));
    toggle();
    expect((await screen.findByRole("alert")).textContent).toBe("Could not read the local action log.");
    refresh();
    expect(await screen.findByRole("alert")).toBeTruthy();
    refresh();
    expect(await screen.findByText("No events recorded.")).toBeTruthy();
    expect(screen.queryByText(/Auto/)).toBeNull();
    refresh();
    await screen.findByText("Events shown · 1/1");
    fireEvent.click(screen.getByRole("checkbox", { name: "Problems only" }));
    expect(screen.getByText("No problems recorded.")).toBeTruthy();
    expect(calls).toEqual(Array(4).fill("POST /earendel/diagnostics/preview"));
  });

  it("keeps cards separate, including compact cards without steps and jobs without a message", async () => {
    const calls = fakeHost((_method, _path, body) => [200, trace((body as { id: string }).id)]);
    const jobs = [job({ id: "a", message_id: "one" }), job({ id: "b", message_id: "two" }), job({ id: "c", message_id: "" })];
    renderPage(<JobList jobs={jobs} now={0} heading={(j) => j.id} density="compact" />);
    for (const button of screen.getAllByRole("button", { name: /Show the steps/ })) fireEvent.click(button);
    expect(calls).toEqual([]);
    expect(screen.getAllByRole("button", { name: "Action log" })).toHaveLength(2);
    const [a, b] = screen.getAllByRole("group");
    fireEvent.click(within(a!).getByRole("button", { name: "Action log" }));
    expect(await within(a!).findByText(/one$/)).toBeTruthy();
    expect(within(b!).queryByText(/one$/)).toBeNull();
    expect(calls).toHaveLength(1);
  });

  it("ignores late responses after closing, reopening and switching the message under the same card", async () => {
    fakeHost(() => undefined);
    const pending: ((res: Response) => void)[] = [];
    vi.stubGlobal("fetch", () => new Promise<Response>((resolve) => pending.push(resolve)));
    const resolve = (i: number, model: string) => act(async () => pending[i]!(new Response(JSON.stringify(trace(model)))));
    const { rerender } = render(card("first"));
    toggle();
    toggle();
    toggle();
    await resolve(1, "current");
    await resolve(0, "expired");
    expect(screen.getByText(/current$/)).toBeTruthy();
    expect(screen.queryByText(/expired$/)).toBeNull();
    refresh();
    rerender(card("second"));
    expect(screen.getByRole("button", { name: "Action log" }).getAttribute("aria-expanded")).toBe("false");
    expect(pending).toHaveLength(3);
    toggle();
    await resolve(3, "new model");
    await resolve(2, "stale model");
    expect(screen.getByText(/new model$/)).toBeTruthy();
    expect(screen.queryByText(/stale model$/)).toBeNull();
  });

  it("explains an interrupted request in Italian without substituting the requested model", async () => {
    const calls = fakeHost(() => [200, trace(null, [
      { kind: "job", name: "Worker", outcome: "stopped" },
      { kind: "tool", name: "write_file", outcome: "unknown" },
      { kind: "write", name: "apply_edit", outcome: "edit_source_missing" },
      { kind: "check", outcome: "ok" },
    ])]);
    renderPage(card("msg-it"), "it");
    fireEvent.click(screen.getByRole("button", { name: "Registro azioni" }));
    fireEvent.click(await screen.findByRole("checkbox", { name: "Solo problemi" }));
    expect(screen.getByText("Eventi visibili · 3/4")).toBeTruthy();
    expect(screen.getByText("Testo da sostituire non trovato")).toBeTruthy();
    expect(screen.getByText("Modello nel registro del lavoro · Worker")).toBeTruthy();
    expect(screen.getByText("Non rilevato")).toBeTruthy();
    expect(screen.queryByText(/Auto/)).toBeNull();
    expect(calls).toEqual(["POST /earendel/diagnostics/preview"]);
  });
});

import { describe, expect, it } from "vitest";
import type { Routine } from "./api";
import { afterSave, distinctNames, failure, minuteOf, needsWatch, runLine, scheduleOf, TEMPLATES, when } from "./model";

const routine = (over: Partial<Routine> = {}): Routine => ({ id: "r1", name: "Tests", request: "Run the tests", project_id: "p1", schedule: { kind: "daily", time: "09:00" }, ...over });

describe("routines model", () => {
  it("reads a time as typed: «9», «09:30», «9.30»; refuses anything else", () => {
    expect(minuteOf("9")).toBe(540);
    expect(minuteOf(" 09:30 ")).toBe(570);
    expect(minuteOf("9.30")).toBe(570);
    expect(minuteOf("23:59")).toBe(1439);
    for (const bad of ["24", "9:60", "", "9:", "a", "123", "9:3:0", "-1"]) expect(minuteOf(bad)).toBeNull();
  });

  it("builds the host's schedule, clamping hours to 1–168", () => {
    expect(scheduleOf({ kind: "daily", minute: 485, weekday: 0, hours: 2 })).toEqual({ kind: "daily", time: "08:05" });
    expect(scheduleOf({ kind: "weekly", minute: 960, weekday: 4, hours: 2 })).toEqual({ kind: "weekly", weekday: 4, time: "16:00" });
    expect(scheduleOf({ kind: "hours", minute: 0, weekday: 0, hours: 200 })).toEqual({ kind: "hours", hours: 168 });
    expect(scheduleOf({ kind: "hours", minute: 0, weekday: 0, hours: 0 })).toEqual({ kind: "hours", hours: 1 });
  });

  it("names a time relative to today, else by weekday and date", () => {
    const now = new Date(2026, 11, 4, 10, 0);
    const at = (d: Date) => d.getTime() / 1000;
    expect(when("en", at(new Date(2026, 11, 4, 9, 0)), now)).toBe("today at 09:00");
    expect(when("en", at(new Date(2026, 11, 5, 9, 0)), now)).toBe("tomorrow at 09:00");
    expect(when("it", at(new Date(2026, 11, 3, 18, 0)), now)).toBe("ieri alle 18:00");
    expect(when("en", at(new Date(2026, 11, 11, 18, 0)), now)).toBe("Friday 11 December at 18:00");
    expect(when("it", at(new Date(2026, 11, 11, 18, 0)), now)).toBe("venerdì 11 dicembre alle 18:00");
    expect(when("en", at(new Date(2027, 0, 8, 7, 5)), now)).toBe("Friday 8 January 2027 at 07:05");
  });

  it("says a run's outcome, time, how it started and why", () => {
    const now = new Date(2026, 11, 4, 10, 0);
    const started = new Date(2026, 11, 4, 8, 0).getTime() / 1000;
    expect(runLine("en", { due: started, started, outcome: "failed", manual: true, late: true, detail: "monitor_failed: exit 2" }, now)).toBe(
      "Failed · today at 08:00 · run by hand · late · the check command did not answer (exit 2)",
    );
    expect(runLine("en", { due: started, outcome: "weird" }, now)).toBe("Unknown · today at 08:00");
    // A run in Earendel's own chat ends as its answer did (session 2's runner): delivered, answered, cancelled, failed.
    expect(["delivered", "answered", "cancelled", "failed"].map((outcome) => runLine("en", { due: started, outcome }, now).split(" · ")[0])).toEqual(["Delivered", "Answered in the chat", "Cancelled", "Failed"]);
    expect(runLine("it", { due: started, outcome: "cancelled" }, now).split(" · ")[0]).toBe("Annullato");
  });

  it("watches while a run waits, runs, or its last outcome still says running", () => {
    expect(needsWatch({ routines: [routine()] })).toBe(false);
    expect(needsWatch({ routines: [routine()], running: "r1" })).toBe(true);
    expect(needsWatch({ routines: [routine()], starting: "r1" })).toBe(true);
    expect(needsWatch({ routines: [routine({ pending: {} })] })).toBe(true);
    expect(needsWatch({ routines: [routine({ last_run: { due: 1, outcome: "running" } })] })).toBe(true);
  });

  it("shows a saved routine at once, in its place or at the end", () => {
    const list = [routine(), routine({ id: "r2", name: "Two" })];
    expect(afterSave(list, routine({ id: "r2", name: "Renamed" })).map((r) => r.name)).toEqual(["Tests", "Renamed"]);
    expect(afterSave(list, routine({ id: "r3", name: "New" })).map((r) => r.id)).toEqual(["r1", "r2", "r3"]);
    expect(afterSave(list, undefined)).toBe(list);
  });

  it("says why a save was refused", () => {
    expect(failure("en", "invalid_schedule_hours")).toBe("Choose from 1 to 168 hours.");
    expect(failure("en", "project_missing")).toBe("Choose an existing project.");
    expect(failure("en", undefined)).toBe("It could not be saved. Try again shortly.");
  });

  it("keeps the six templates of today's app", () => {
    expect(TEMPLATES).toHaveLength(6);
    expect(TEMPLATES.filter((t) => t.monitor).map((t) => t.monitor)).toEqual(["python3 -m unittest", "ls -lR"]);
  });
});

// 6c on 5178 (2026-12-06): two Arc projects both named «Arc · 2026-12-05 09:22 · index.html» could not be told apart.
describe("the routine editor's project list", () => {
  it("adds the end of the id only to names shared by more than one project", () => {
    expect(
      distinctNames([
        { id: "arc-20261205-0922-aaa111", name: "Arc · 09:22 · index.html" },
        { id: "arc-20261205-0922-bbb222", name: "Arc · 09:22 · index.html" },
        { id: "site", name: "Site" },
      ]),
    ).toEqual([
      { id: "arc-20261205-0922-aaa111", label: "Arc · 09:22 · index.html · aaa111" },
      { id: "arc-20261205-0922-bbb222", label: "Arc · 09:22 · index.html · bbb222" },
      { id: "site", label: "Site" },
    ]);
  });
});

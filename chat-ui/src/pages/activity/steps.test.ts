import { describe, expect, it } from "vitest";
import { commandStep, foldNotes, foldSteps, testCounts } from "./steps";

// Cases lifted from packaging/WorkspaceExtrasCheck.swift (testCounts, activityText, activitySteps).
describe("testCounts", () => {
  it("reads unittest, pytest and cargo summaries", () => {
    expect(testCounts("Ran 37 tests in 0.05s\n\nOK")).toEqual({ passed: 37, failed: 0 });
    expect(testCounts("Ran 10 tests in 0.1s\nFAILED (failures=2, errors=1)")).toEqual({ passed: 7, failed: 3 });
    expect(testCounts("===== 22 passed, 2 failed in 1.2s =====")).toEqual({ passed: 22, failed: 2 });
    expect(testCounts("test result: ok. 5 passed; 0 failed; 0 ignored\ntest result: ok. 3 passed; 1 failed;")).toEqual({ passed: 8, failed: 1 });
    expect(testCounts("# pass 4\n# fail 1")).toEqual({ passed: 4, failed: 1 });
  });
  it("has nothing to count in other output, or in counts too large to trust", () => {
    expect(testCounts("hello")).toBeNull();
    expect(testCounts("99999999999999999999 passed, 1 passed")).toBeNull();
  });
});

describe("commandStep", () => {
  const step = (command: string, exit_code: number | null = 0, output_tail?: string) => commandStep("en", { command, exit_code, output_tail });
  it("words each kind of command, the raw line kept behind", () => {
    expect(step("python3 -m unittest", 0, "Ran 22 tests in 0.1s\n\nOK")).toMatchObject({ text: "Ran the tests: 22 passed", ok: true });
    expect(step("pytest -q", 1, "1 passed, 2 failed")).toMatchObject({ text: "Ran the tests: 2 failed of 3", ok: false });
    expect(step("cargo build", 101)).toMatchObject({ text: "Built the project: did not succeed", ok: false });
    expect(step("pip install requests")).toMatchObject({ text: "Installed the dependencies", ok: true });
    expect(step("python3 main.py dati.csv")).toMatchObject({ text: "Started the program", ok: true });
    expect(step("ls -la")).toMatchObject({ text: "Ran a command", ok: true });
    expect(step("ls -la", null)).toMatchObject({ text: "Ran a command", ok: null });
    expect(step("ls -la").command.command).toBe("ls -la");
  });
  it("separates the process status from any test totals in its output", () => {
    expect(step("sleep 50", -9)).toMatchObject({ text: "Ran a command · No normal exit (status -9)", ok: null });
    expect(step("node --test", -9, "# pass 21\n# fail 0")).toMatchObject({ text: "Ran the tests: 21 passed · No normal exit (status -9)", ok: null });
    expect(step("node --test", -9, "# pass 20\n# fail 1")).toMatchObject({ text: "Ran the tests: 1 failed of 21 · No normal exit (status -9)", ok: false });
    expect(step("npm test && npm run build", 2, "# pass 21\n# fail 0")).toMatchObject({ text: "Ran the tests: 21 passed · Exit 2", ok: false });
  });

  it("speaks Italian when the app does", () => {
    expect(commandStep("it", { command: "pytest -q", exit_code: 1, output_tail: "1 passed, 2 failed" }).text).toBe("Ha eseguito i test: 2 falliti su 3");
    expect(commandStep("it", { command: "cargo test", exit_code: 0, output_tail: "test result: ok. 1 passed; 0 failed;" }).text).toBe("Ha eseguito i test: 1 passato");
    expect(commandStep("it", { command: "make", exit_code: 2 }).text).toBe("Ha compilato il progetto: non riuscito");
  });
});

describe("foldSteps", () => {
  it("folds the same words in a row into one step, keeping the last command", () => {
    const steps = foldSteps("en", [
      { command: "ls a", exit_code: 0 },
      { command: "ls b", exit_code: 0 },
      { command: "npm install", exit_code: 0 },
    ]);
    expect(steps.map((s) => [s.text, s.times, s.command.command])).toEqual([
      ["Ran a command", 2, "ls b"],
      ["Installed the dependencies", 1, "npm install"],
    ]);
  });
});

describe("foldNotes", () => {
  const note = (seq: number, title: string, status: "ok" | "error" | "running" = "ok") => ({ seq, at: seq, kind: "note" as const, title, status });
  it("folds the host's same step in a row, as today's app folds repeated commands", () => {
    const folded = foldNotes([note(1, "Preparing"), note(2, "Fixing and checking"), note(3, "Fixing and checking"), note(4, "Fixing and checking", "error"), note(5, "Building")]);
    expect(folded.map((f) => [f.step.title, f.step.status, f.times])).toEqual([
      ["Preparing", "ok", 1],
      ["Fixing and checking", "ok", 2],
      ["Fixing and checking", "error", 1],
      ["Building", "ok", 1],
    ]);
  });
});

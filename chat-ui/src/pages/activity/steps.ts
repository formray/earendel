import type { DeliveredCommand, JobStep } from "@/contract";
import { commandStatus } from "@/state/commandStatus";
import { translate, type Lang } from "@/i18n/i18n";

/** One step of a job in plain words, its raw command kept for who asks (WorkspaceLocal.swift `ActivityStep`). */
export type Step = { text: string; ok: boolean | null; command: DeliveredCommand; times: number };

/**
 * Tests passed and failed in a test run's output (WorkspaceLocal.swift `testCounts`): unittest, pytest,
 * cargo, go, swift, node. `null` when there is nothing to count or a count is too large to trust.
 */
export function testCounts(output: string): { passed: number; failed: number } | null {
  let invalid = false;
  const numbers = (pattern: string) =>
    [...output.matchAll(new RegExp(pattern, "g"))].map((m) => {
      const n = Number(m[1]);
      if (!Number.isSafeInteger(n)) invalid = true;
      return Number.isSafeInteger(n) ? n : 0;
    });
  const sum = (pattern: string) => numbers(pattern).reduce((a, b) => a + b, 0);
  let passed: number;
  let failed: number;
  const ran = numbers(String.raw`Ran (\d+) tests?`).at(-1);
  if (output.includes("test result:")) {
    passed = sum(String.raw`test result: \w+\. (\d+) passed`);
    failed = sum(String.raw`(\d+) failed;`);
  } else if (ran !== undefined) {
    failed = (numbers(String.raw`failures=(\d+)`).at(-1) ?? 0) + (numbers(String.raw`errors=(\d+)`).at(-1) ?? 0);
    passed = Math.max(0, ran - failed);
  } else {
    passed = sum(String.raw`(\d+) passed`) + sum(String.raw`# pass (\d+)`);
    failed = sum(String.raw`(\d+) failed`) + sum(String.raw`(\d+) errors?\b`) + sum(String.raw`# fail (\d+)`);
    if (!passed && !failed && !invalid) return null;
  }
  return invalid || !Number.isSafeInteger(passed + failed) ? null : { passed, failed };
}

const has = (line: string, words: string[]) => words.some((w) => line.includes(w));

/** The verb for a command line, by the words in it (WorkspaceLocal.swift `activityText`). */
function verbOf(line: string): string {
  if (has(line, ["unittest", "pytest", "cargo test", "npm test", "go test", "swift test", "ctest", "make test", "node --test"])) return TESTS;
  if (has(line, ["pip install", "npm install", "npm ci", "cargo fetch", "cargo add", "brew install", "installa ", "uv add", "uv sync"])) return "Installed the dependencies";
  if (has(line, ["cargo build", "swift build", "swiftc", "go build", "npm run build", "make", "cmake", "clang", "gcc", "tsc", "xcodebuild"])) return "Built the project";
  if (has(line, ["python", "node ", "./", "cargo run", "go run", "swift run"])) return "Started the program";
  return "Ran a command";
}

const TESTS = "Ran the tests";

/** «Ran the tests: 22 passed», «Built the project: did not succeed», «Ran a command». */
export function commandStep(lang: Lang, command: DeliveredCommand): Step {
  const verb = verbOf(command.command.toLowerCase());
  const counts = verb === TESTS ? testCounts(command.output_tail ?? "") : null;
  const code = command.exit_code;
  const said = (text: string, ok: boolean | null): Step => {
    // A printed test total describes the tests, not the exit of a compound command or a stopped runner.
    if (code != null && (code < 0 || (code > 0 && ok === true))) {
      text += ` · ${commandStatus(lang, code)}`;
      ok = code > 0 || ok === false ? false : null;
    }
    return { text, ok, command, times: 1 };
  };
  if (counts) {
    const { passed, failed } = counts;
    if (!failed) return said(translate(lang, passed === 1 ? "Ran the tests: 1 passed" : "Ran the tests: {n} passed", { n: passed }), true);
    return said(translate(lang, failed === 1 ? "Ran the tests: 1 failed of {total}" : "Ran the tests: {n} failed of {total}", { n: failed, total: passed + failed }), false);
  }
  if (code == null || code < 0) return said(translate(lang, verb), null);
  return code === 0 ? said(translate(lang, verb), true) : said(translate(lang, "{verb}: did not succeed", { verb: translate(lang, verb) }), false);
}

/** The job's commands in plain words, the same words in a row folded into one step (`activitySteps`). */
export function foldSteps(lang: Lang, commands: DeliveredCommand[]): Step[] {
  const steps: Step[] = [];
  for (const c of commands) {
    const step = commandStep(lang, c);
    const last = steps.at(-1);
    if (last && last.text === step.text && last.ok === step.ok) steps[steps.length - 1] = { ...last, times: last.times + 1, command: c };
    else steps.push(step);
  }
  return steps;
}

/** The host's steps, the same title and outcome in a row folded into one (the latest kept). */
export function foldNotes(steps: JobStep[]): { step: JobStep; times: number }[] {
  const out: { step: JobStep; times: number }[] = [];
  for (const step of steps) {
    const last = out.at(-1);
    if (last && last.step.title === step.title && last.step.status === step.status) out[out.length - 1] = { step, times: last.times + 1 };
    else out.push({ step, times: 1 });
  }
  return out;
}

export const STEP_DATA_STRINGS = [
  TESTS,
  "Installed the dependencies",
  "Built the project",
  "Started the program",
  "Ran a command",
  "Ran the tests: 1 passed",
  "Ran the tests: {n} passed",
  "Ran the tests: 1 failed of {total}",
  "Ran the tests: {n} failed of {total}",
  "{verb}: did not succeed",
];

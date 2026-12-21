// Run from any working directory with Node.js. Inputs are small deterministic files.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

function firstDifference(a, b) {
  const end = Math.min(a.length, b.length);
  for (let i = 0; i < end; i++) if (a[i] !== b[i]) return i;
  return a.length === b.length ? null : end;
}

function identity(bytes) {
  return { bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
}

try {
  const paths = process.argv.slice(2);
  if (paths.length !== 3) throw new Error("Usage: node compare.mjs EXPECTED BEFORE AFTER");
  const [expected, before, after] = paths.map((path) => readFileSync(path));
  const result = (bytes) => ({
    ...identity(bytes),
    matchesExpected: bytes.equals(expected),
    firstDifferenceFromExpected: firstDifference(expected, bytes),
  });
  const report = {
    expected: identity(expected),
    before: result(before),
    after: result(after),
    firstDifferenceFromBefore: firstDifference(before, after),
  };
  console.log(JSON.stringify(report, null, 2));
  process.exitCode = report.after.matchesExpected ? 0 : 1;
} catch (error) {
  console.error(error.message);
  process.exitCode = 2;
}

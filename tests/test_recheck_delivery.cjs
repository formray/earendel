// Exercise the recheck-delivery skill using an actual single-file converter and a separate recipient folder.
// Set TMPDIR to retain the sample app and the comparison reports in a chosen scratch directory.
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { test } = require("node:test");

const compare = resolve(__dirname, "../docs/skills/recheck-delivery/scripts/compare.mjs");
const root = mkdtempSync(join(tmpdir(), "recheck-"));
console.log("Recheck fixture", root);

function node(cwd, args, expectedExit) {
  const run = spawnSync(process.execPath, args, { cwd, encoding: "utf8" });
  assert.ifError(run.error);
  assert.equal(run.status, expectedExit, run.stderr || run.stdout);
  if (expectedExit !== 2) assert.equal(run.stderr, "");
  return run;
}

test("support negative readings, catch dropped zeroes, then copy and rerun the corrected file alone", () => {
  const examples = [
    { name: "signed", input: "-2\n3\n", expected: "-4\n6\n" },
    { name: "control", input: "1\n0\n", expected: "2\n0\n" },
  ];
  for (const { name, input, expected } of examples) {
    writeFileSync(join(root, name + ".in"), input);
    writeFileSync(join(root, name + ".expected"), expected);
  }

  function runVersion(version, predicate) {
    const dir = join(root, version);
    mkdirSync(dir);
    const file = join(dir, "double.mjs");
    if (version === "delivery") {
      copyFileSync(join(root, "fixed/double.mjs"), file);
      assert.deepEqual(readFileSync(file), readFileSync(join(root, "fixed/double.mjs")));
    } else {
      writeFileSync(file, `import { readFileSync } from "node:fs";
const values = readFileSync(process.argv[2], "utf8").trim().split("\\n").map(Number);
for (const n of values) if (${predicate}) console.log(n * 2);
`);
    }
    for (const { name } of examples) {
      const result = node(dir, ["double.mjs", join(root, name + ".in")], 0);
      writeFileSync(join(dir, name + ".out"), result.stdout);
    }
  }

  function report(name, before, after, code) {
    const args = [compare, name + ".expected", before + "/" + name + ".out", after + "/" + name + ".out"];
    const { stdout } = node(root, args, code);
    writeFileSync(join(root, name + "-" + before + "-" + after + ".json"), stdout);
    return JSON.parse(stdout);
  }

  runVersion("before", "n >= 0");
  runVersion("broken", "n !== 0");
  const change = report("signed", "before", "broken", 0);
  assert.equal(change.before.matchesExpected, false);
  assert.equal(change.after.matchesExpected, true);
  const regression = report("control", "before", "broken", 1);
  assert.equal(regression.before.matchesExpected, true);
  assert.equal(regression.after.matchesExpected, false);
  assert.equal(regression.after.firstDifferenceFromExpected, 2);

  runVersion("fixed", "Number.isFinite(n)");
  runVersion("delivery");
  for (const { name, input, expected } of examples) {
    assert.equal(report(name, "broken", "fixed", 0).after.matchesExpected, true);
    const copy = report(name, "fixed", "delivery", 0);
    assert.equal(copy.firstDifferenceFromBefore, null);
    assert.equal(copy.before.sha256, copy.after.sha256);
    assert.equal(readFileSync(join(root, "delivery", name + ".out"), "utf8"), expected);
    assert.equal(readFileSync(join(root, name + ".in"), "utf8"), input);
  }
});

test("a missing capture blocks comparison even if the remaining files match", () => {
  writeFileSync(join(root, "empty"), "");
  const run = node(root, [compare, "empty", "missing", "empty"], 2);
  assert.match(run.stderr, /ENOENT/);
  assert.equal(run.stdout, "");
});

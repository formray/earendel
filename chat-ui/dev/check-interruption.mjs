// bash chat-ui/dev/check-layout.sh --interruption
// Real host, UI, Git and job runner. The browser sees an advertised model, but
// there is no engine. Stop must wake a retry and recovery must respect disk edits.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { chromium } from "playwright-core";

const [work, host] = process.argv.slice(2);
assert.match(host, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.match(basename(work), /^interrupt\.[a-zA-Z0-9]+$/);
const project = join(work, "Aurora");
const command = (file, args) => execFileSync(file, args, { encoding: "utf8" }).trim();
const git = (...args) => command("git", ["-C", project, ...args]);
const db = (sql) => command("/usr/bin/sqlite3", ["-readonly", join(work, "support/chat/chat.db"), sql]);
const latest = () => db("select status from jobs order by rowid desc limit 1");
mkdirSync(project);
git("init", "-q", "-b", "main");
writeFileSync(join(project, "main.py"), "print(7 * 6)\n");
git("add", "main.py");
git("-c", "user.name=QA", "-c", "user.email=qa@example.invalid", "-c", "commit.gpgSign=false", "commit", "-qm", "fixture");
const token = readFileSync(join(work, "support/chat/session-token"), "utf8").trim();
const added = await fetch(host + "/earendel/projects/import", {
  method: "POST",
  headers: { Authorization: "Bearer " + token, "Content-Type": "application/json", "X-Earendel-Window": randomUUID() },
  body: JSON.stringify({ path: project }),
  redirect: "error",
});
assert.equal(added.status, 200);

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1344, height: 868 } });
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  // Leave the actual request path, chat and git APIs untouched.
  await page.route(/\/chat\/v1\/(system|models)(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    if (data.ready) {
      data.ready.engine = data.ready.models = true;
      data.reasons = [];
    }
    if (Array.isArray(data.models)) {
      data.models[0].available = true;
      data.models[0].name = "Fixture model";
    }
    await route.fulfill({ response, json: data });
  });
  const button = (name) => page.getByRole("button", { name, exact: true }).first();
  const open = async () => {
    await page.getByText("Aurora", { exact: true }).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: /Coordinate two agents/ }).click();
  };
  const wait = async (condition, ms) => {
    const start = performance.now();
    while (!condition() && performance.now() - start < ms) await page.waitForTimeout(100);
    assert.ok(condition(), "Timed out waiting for " + condition);
  };
  await page.goto(command("bash", [join(work, "open.sh")]));
  await button("Skip").click({ timeout: 3500 }).catch(() => {});
  await open();
  await page.locator("textarea").first().fill("Exercise the parser with malformed UTF-8 input.");
  await page.locator("textarea").last().fill("Document the command line with two examples.");
  await button("Start queue").click();
  await page.getByText("Running", { exact: true }).first().waitFor();
  await button("Open chat").click();
  const trees = git("worktree", "list", "--porcelain").split("\n").filter((line) => line.startsWith("worktree "));
  const tree = (agent) => trees.find((line) => line.includes("/earendel-agent-" + agent + "-"))?.slice(9);
  const a = tree("a"), b = tree("b");
  assert.ok(a?.startsWith(work + "/projects/") && b?.startsWith(work + "/projects/") && a !== b);
  const journals = join(a, ".earendel/journal");
  await wait(() => readdirSync(a).includes(".earendel") && readdirSync(join(a, ".earendel")).includes("journal")
    && readdirSync(journals).some((file) => file.endsWith(".jsonl") && readFileSync(join(journals, file), "utf8").includes('"model_request"')), 90000);
  await page.waitForTimeout(1000);
  assert.equal(latest(), "running");
  const start = performance.now();
  await button("Stop").click();
  await wait(() => latest() === "stopped", 5000);
  console.log("Stop to persisted state, ms", Math.round(performance.now() - start));
  await page.reload();
  await open();
  await button("Start B only").waitFor();
  assert.equal(db("select count(*) from messages where conversation_id like 'agent_b_%'"), "0");
  await button("Open chat").click();
  const external = 'print("external revision")\n';
  writeFileSync(join(a, "main.py"), external);
  await button("Resume the interrupted project job").click();
  const warning = page.getByText(/review the changed or unreadable files/i).first();
  await warning.waitFor();
  assert.match(await warning.innerText(), /main\.py/);
  assert.doesNotMatch(await warning.innerText(), /\.git/);
  assert.equal(readFileSync(join(a, "main.py"), "utf8"), external);
  assert.equal(db("select count(*) from jobs"), "1");
  assert.equal(git("status", "--porcelain"), "");
  assert.deepEqual(errors, []);
  console.log("Queue restored, B held, external change preserved and source clean.");
} finally {
  await browser.close();
}

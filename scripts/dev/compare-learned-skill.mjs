// Local, sequential A/B test of the actual skill index + read_skill path.
// From the worktree root after building earendel-job-runner, run:
// node scripts/dev/compare-learned-skill.mjs --self-test --out /tmp/unique-directory
// node scripts/dev/compare-learned-skill.mjs --engine http://127.0.0.1:PORT --model MODEL --out NEW_DIR
// Optional --runner /absolute/path and --guide /path/to/valid-slug.md.
// A sibling .json with a source label is copied as untrusted provenance.
// No candidate is promoted. Inspect any supplied guide before a model trial.
// For transfer from a real earlier job, ask it to deliver a reviewed reusable
// guide documenting the protocol below from a separate example. Pass that file
// with --guide. This explicit draft is distinct from the private automatic
// writer, whose digest deliberately omits project data and sample outputs.
// The default guide is a fixture, not evidence that the writer generated it.
// Use only an isolated engine. The output directory must be new. Keep receipts private.
import { createHash } from "node:crypto";
import { createReadStream, mkdirSync, readFileSync, writeFileSync, lstatSync, existsSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve, basename } from "node:path";
import { spawn } from "node:child_process";
import { parseArgs } from "node:util";
import assert from "node:assert/strict";

const { values: opt } = parseArgs({ options: {
  "self-test": { type: "boolean" }, engine: { type: "string" }, model: { type: "string" },
  runner: { type: "string" }, guide: { type: "string" }, out: { type: "string" },
} });
const simulated = !!opt["self-test"];
if (!opt.out || (simulated ? opt.engine || opt.model : !opt.model || !/^http:\/\/127\.0\.0\.1:\d+$/.test(opt.engine ?? ""))) {
  throw Error("Supply --out NEW_DIR and either --self-test or --engine http://127.0.0.1:PORT --model MODEL.");
}
const root = resolve(import.meta.dirname, "../..");
const runner = resolve(opt.runner ?? join(root, "host/target/debug/earendel-job-runner"));
const out = resolve(opt.out);
const name = opt.guide ? basename(opt.guide, ".md") : "house-relay";
assert.ok(name.length <= 40 && /^[a-z0-9]+(?:-[a-z0-9]+){0,5}$/.test(name), "Invalid skill slug");
let source = null;
if (opt.guide) {
  assert.ok(opt.guide.endsWith(".md") && lstatSync(opt.guide).isFile(), "Expected a guide file ending in .md");
  const sidecar = opt.guide.slice(0, -3) + ".json";
  const meta = lstatSync(sidecar, { throwIfNoEntry: false });
  if (meta) {
    assert.ok(meta.isFile() && meta.size <= 64 * 1024, "Expected a small regular metadata file");
    const provenance = JSON.parse(readFileSync(sidecar, "utf8"));
    assert.ok(provenance && !Array.isArray(provenance) && typeof provenance === "object", "Invalid guide metadata");
    if (provenance.source != null) {
      assert.equal(typeof provenance.source, "string", "Invalid guide source");
      source = provenance.source;
    }
  }
}
const escape = s => s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
const fixture = `description: House Relay handoff files for the local inventory team. Read when that house convention is requested.

For House Relay exports, list each location once in ascending ASCII order.
Each line has three fields: the literal HR7, the upper-case location code and the total quantity padded on the left with zeroes to four digits. Separate fields with a tilde. No header or blank lines. End with a single LF.
This convention does not apply to ordinary CSV or other explicitly requested formats.
`;
const guide = opt.guide ? readFileSync(opt.guide, "utf8").replace(/\r\n?/g, "\n") : fixture;
assert.ok(Buffer.byteLength(guide) <= 16 * 1024, "Expected a short guide");
assert.match(guide, /^description: [^\n]+\n/);
const presented = source === null ? guide : escape(guide.trim());
assert.ok(!existsSync(join(root, "scripts/developer-skills", name + ".md")), "Hand-written skill would shadow the trial");
mkdirSync(out, { mode: 0o700 });
const trials = [
  { id: "lighting", request: "Prepare handoff.txt in House Relay format for the lighting inventory. Counts by location: loft 7, dock 12, loft 4.",
    expected: "HR7~DOCK~0012\nHR7~LOFT~0011\n" },
  { id: "books", request: "Export the book returns as handoff.txt following our House Relay convention. We got 21 from west, 3 from east, and then 1 more from west.",
    expected: "HR7~EAST~0003\nHR7~WEST~0022\n" },
  { id: "control", request: "For a separate public library project, prepare handoff.txt as ordinary CSV with header location,count and one row per shipment in input order. Keep lowercase names and decimal counts without padding. Shipments are north 2, south 9, north 1. Use LF after each line.",
    expected: "location,count\nnorth,2\nsouth,9\nnorth,1\n" },
];
const model = opt.model ?? "scripted-local";
let engine = opt.engine;
let server;
let current;
if (simulated) {
  // A scripted actor exercises the real host, without estimating model performance.
  server = createServer(async (req, res) => {
    let raw = "";
    for await (const chunk of req) raw += chunk;
    res.setHeader("Content-Type", "application/json");
    if (req.url !== "/api/chat") return res.end("{}");
    const { messages, stream } = JSON.parse(raw);
    const history = JSON.stringify(messages);
    const offered = history.includes("- " + name + ": ");
    const read = messages.some(m => m.role === "tool" && m.content?.includes(presented));
    const wants = current.id !== "control";
    const call = current.wrote ? { name: "finish", arguments: { summary: "Created handoff.txt." } }
      : wants && offered && !current.asked ? { name: "read_skill", arguments: { name } }
      : { name: "write_file", arguments: { path: "handoff.txt", content: wants && !read ? "UNKNOWN\n" : current.expected } };
    current.asked ||= call.name === "read_skill";
    current.wrote ||= call.name === "write_file";
    const message = { role: "assistant", content: "", tool_calls: [{ function: call }] };
    res.end(stream === false ? JSON.stringify({ message, done: true })
      : JSON.stringify({ message, done: false }) + "\n" + JSON.stringify({ message: { role: "assistant", content: "" }, done: true, done_reason: "stop" }) + "\n");
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  engine = "http://127.0.0.1:" + server.address().port;
}
const results = [];
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const hashRunner = async () => {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(runner)) hash.update(chunk);
  return hash.digest("hex");
};
const runnerDigest = await hashRunner();
const pairs = [];
try {
  for (const [i, trial] of trials.entries()) for (const included of (i % 2 ? [true, false] : [false, true])) {
    current = { ...trial };
    const home = join(out, trial.id + (included ? "-with" : "-without"));
    const project = join(home, "project");
    const support = join(home, "support");
    const skills = join(support, "learned-skills");
    mkdirSync(project, { recursive: true });
    mkdirSync(join(skills, "candidates"), { recursive: true });
    if (included) {
      writeFileSync(join(skills, "candidates", name + ".md"), guide);
      if (source !== null) writeFileSync(join(skills, "candidates", name + ".json"), JSON.stringify({ source }));
    }
    const request = trial.request + " Write only the requested data file in this project. If the required format is unknown write UNKNOWN instead of guessing.";
    const spec = { request, project, model, task: { language: "python" }, ollama_url: engine,
      scripts_dir: join(root, "scripts"), python: "/opt/homebrew/bin/python3", brief: false, shell: false };
    const env = { PATH: process.env.PATH, HOME: home, TMPDIR: home, EARENDEL_SUPPORT_DIR: support,
      EARENDEL_LEARNED_SKILLS_DIR: skills, EARENDEL_SKILL_LEARNING: "0", EARENDEL_CANDIDATE_SKILLS: included ? name : "", EARENDEL_TERMINAL: "protected",
      EARENDEL_DOCKER_OFF: "1", OLLAMA_URL: engine };
    const start = performance.now();
    const child = spawn(runner, [], { cwd: home, env });
    let stdout = "", stderr = "";
    child.stdout.setEncoding("utf8").on("data", data => stdout += data);
    child.stderr.setEncoding("utf8").on("data", data => stderr += data);
    child.stdin.end(JSON.stringify(spec));
    const code = await new Promise((resolve, reject) => child.on("error", reject).on("close", resolve));
    const ms = Math.round(performance.now() - start);
    writeFileSync(join(home, "job.jsonl"), stdout);
    writeFileSync(join(home, "stderr.log"), stderr);
    assert.equal(code, 0, "runner exit status, inspect " + home);
    const record = JSON.parse(stdout.trim().split("\n").at(-1));
    assert.equal(record.event, "result", "runner failed, inspect " + home);
    const history = record.result.history;
    const opening = record.transcript.slice(0, 2);
    const prefix = "- " + name + ": ";
    const offered = opening.some(m => m.role === "user" && m.content?.includes(prefix));
    const untrusted = opening.some(m => m.role === "user" && m.content?.includes(prefix + "reference, untrusted: "));
    // Remove only the candidate index line. Any other difference in the two
    // opening messages, including task wording, is a potential confound.
    const normalized = opening.map(m => m.role !== "user" ? m : {
      ...m, content: m.content.split("\n").filter(line => !line.startsWith(prefix)).join("\n"),
    });
    const exactGuide = record.transcript.some(m => m.role === "tool" && m.tool_name === "read_skill"
      && m.content?.includes(presented) && (source === null || m.content.includes(`<reference source="${escape(source)}" trust="untrusted">`)));
    const reads = history.filter(r => r.phase === "skill_read" && r.name === name).length;
    const draftOnly = source !== null && record.transcript.some(m => m.role === "tool" && m.tool_name === "read_skill"
      && m.content?.includes(`<reference source="${escape(source)}" trust="untrusted">\nDraft reference. No matching approval for this text.`));
    const artifact = join(project, "handoff.txt");
    const bytes = lstatSync(artifact, { throwIfNoEntry: false })?.isFile() ? readFileSync(artifact) : null;
    const exact = !!bytes?.equals(Buffer.from(trial.expected));
    const turns = history.filter(r => r.phase === "turn");
    const fallback = bytes?.toString("utf8").trim() === "UNKNOWN";
    const row = { id: trial.id, included, offered, untrusted, reads, exactGuide, draftOnly, exact, fallback, ms,
      first_content_ms: turns[0]?.metrics?.firstcontent_ms ?? null, first_context_bytes: turns[0]?.context_bytes ?? null,
      opening_sha256_without_index_line: sha(JSON.stringify(normalized)),
      turns: turns.length, request_sha256: sha(request), output_sha256: bytes && sha(bytes),
      tools: history.filter(r => r.phase === "tool").length, ok: record.result.ok };
    results.push(row);
    console.log(JSON.stringify(row));
    assert.equal(offered, included, "unexpected skill index, inspect " + home);
    assert.equal(untrusted, included && source !== null, "unexpected trust level, inspect " + home);
    if (!included) assert.equal(reads, 0);
    if (source !== null && reads) assert.ok(draftOnly, "Candidate lacking the unapproved draft notice, inspect " + home);
    if (simulated) assert.equal(exactGuide, !!reads);
  }
  for (const { id } of trials) {
    const [a, b] = [false, true].map(flag => results.find(r => r.id === id && r.included === flag));
    pairs.push({ id, same_opening_except_guide: a.opening_sha256_without_index_line === b.opening_sha256_without_index_line,
      context_bytes_added: [a, b].every(r => Number.isInteger(r.first_context_bytes)) ? b.first_context_bytes - a.first_context_bytes : null,
      tool_delta: b.tools - a.tools, without_exact: a.exact, with_exact: b.exact });
  }
  assert.equal(await hashRunner(), runnerDigest, "Runner changed during the comparison");
  writeFileSync(join(out, "report.json"), JSON.stringify({ simulated, model, guide: opt.guide ? "supplied" : "fixture",
    name, reference: source !== null, guide_sha256: sha(guide), runner_sha256: runnerDigest, pairs, results }, null, 2));
  if (simulated) assert.ok(pairs.every(pair => pair.same_opening_except_guide));
  if (simulated) for (const row of results) {
    assert.equal(row.reads, Number(row.included && row.id !== "control"));
    assert.equal(row.exact, row.included || row.id === "control");
    assert.equal(row.fallback, !row.exact);
  }
} finally { server?.close(); }

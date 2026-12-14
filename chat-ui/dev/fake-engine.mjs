#!/usr/bin/env node
// A scripted stand-in for the engine's Ollama-compatible API, for trying the web chat's controls
// against an isolated host without running a model (the M2's engine is shared and measured).
// It never decides anything about the request: words in the person's last message pick a script.
//
//   node chat-ui/dev/fake-engine.mjs [port] [log-file]
//
// Scripts (case-insensitive words in the last user message):
//   think    thinking first, then the answer       slow     about 8 tokens/s (to try Stop)
//   file     a write_file tool call (notes.md)     long     a long Markdown answer with code and math
//   project  a start_project tool call             empty    an empty answer
//   fail     the engine answers 500             burst    1,500 small deltas 2 ms apart (to measure the page)
// Anything else: a short Markdown answer that quotes the message.
// Job turns (the developer job's tools, no start_project) get a scripted job: write a file, run it, finish.
// "readme" in the request also writes README.md (a job of two files, to try «Undo the other files»).

import http from "node:http";
import fs from "node:fs";

const port = Number(process.argv[2] ?? 47398);
const logFile = process.argv[3];
let transcribed = 0;
// FAKE_MISSING=name,name leaves models out of /api/tags, as on a Mac that has not downloaded them.
const MISSING = (process.env.FAKE_MISSING ?? "").split(",").filter(Boolean);
const MODELS = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding", "inkling2-mini:q8"].filter((m) => !MISSING.includes(m));

const log = (line) => {
  if (logFile) fs.appendFileSync(logFile, `${new Date().toISOString()} ${line}\n`);
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function words(text, size = 3) {
  const out = [];
  const parts = text.split(/(\s+)/);
  for (let i = 0; i < parts.length; i += size * 2) out.push(parts.slice(i, i + size * 2).join(""));
  return out;
}

const LONG = `## A worked example

Here is a small Rust function, then a table and some math.

\`\`\`rust
/// Sums the even numbers.
fn even_sum(xs: &[i64]) -> i64 {
    xs.iter().filter(|x| *x % 2 == 0).sum()
}

fn main() {
    println!("{}", even_sum(&[1, 2, 3, 4]));
}
\`\`\`

| Input | Output |
|---|---|
| \`[1, 2, 3, 4]\` | 6 |
| \`[]\` | 0 |

The sum of the first $n$ even numbers is $$\\sum_{k=1}^{n} 2k = n(n+1).$$

1. Read the slice.
2. Keep the even values.
3. Add them up.

> Quoted note: the function never allocates.

A [link to the Rust book](https://doc.rust-lang.org/book/) and some \`inline code\`.
`;

function lastUser(messages) {
  for (let i = messages.length - 1; i >= 0; i--) if (messages[i].role === "user") return String(messages[i].content ?? "");
  return "";
}

function toolNames(tools) {
  return (tools ?? []).map((t) => t?.function?.name).filter(Boolean);
}

/** The plan for one chat turn: [{kind: "thinking"|"text", text}] and an optional tool call. */
function chatScript(body) {
  const messages = body.messages ?? [];
  const last = messages[messages.length - 1];
  const user = lastUser(messages);
  const lower = user.toLowerCase();
  const offered = toolNames(body.tools);
  if (last?.role === "tool") {
    return { pieces: [{ kind: "text", text: "Done. The file is in the chat, ready to open or download." }] };
  }
  const pieces = [];
  if (/\bthink\b/.test(lower)) {
    pieces.push({ kind: "thinking", text: "The person asked me to think first. I will weigh the request, then answer briefly and clearly." });
  }
  if (/\bempty\b/.test(lower)) return { pieces };
  if (/(?<![-/])\bpage\b/.test(lower) && offered.includes("start_project")) {
    return {
      pieces: [...pieces, { kind: "text", text: "Starting a page job for this." }],
      call: { name: "start_project", arguments: { task: "a one-page greeting site", runtime: "web", delivery: "auto", graphical: false, save_to_desktop: false } },
    };
  }
  if (/\bproject\b/.test(lower) && offered.includes("start_project")) {
    return {
      pieces: [...pieces, { kind: "text", text: "Starting a project job for this." }],
      call: { name: "start_project", arguments: { task: "a hello script that prints a greeting", runtime: "python", delivery: "auto", graphical: false, save_to_desktop: false } },
    };
  }
  if (/\bfile\b/.test(lower) && offered.includes("write_file")) {
    return {
      pieces: [...pieces, { kind: "text", text: "Writing the file now." }],
      call: { name: "write_file", arguments: { path: "notes.md", content: `# Notes\n\nWritten for: ${user.slice(0, 200)}\n\n- one\n- two\n` } },
    };
  }
  if (/\bburst\b/.test(lower)) {
    const lines = Array.from({ length: 500 }, (_, i) => `${i + 1}. Line ${i + 1} of the burst, with \`code ${i}\` and *emphasis*.`);
    return { pieces: [...pieces, { kind: "text", text: lines.join("\n") + "\n\nEnd of the burst." }], burst: true };
  }
  if (/\b(long|slow)\b/.test(lower)) return { pieces: [...pieces, { kind: "text", text: LONG }] };
  return { pieces: [...pieces, { kind: "text", text: `You wrote: **${user.slice(0, 300)}**\n\nThis is a scripted answer from the test engine, with \`code\` and a list:\n\n- first\n- second\n` }] };
}

/** A developer job turn: write hello.py, run it, finish (a page job: write index.html, finish); each step after the previous tool result. */
function jobScript(body) {
  const messages = body.messages ?? [];
  const offered = toolNames(body.tools);
  const toolTurns = messages.filter((m) => m.role === "tool").length;
  const pick = (...names) => names.find((n) => offered.includes(n));
  const write = pick("write_file", "write");
  const run = pick("run_command", "run_check", "shell", "bash");
  const finish = pick("finish", "deliver", "done");
  const steps = [];
  // The job's own request is the person's message (the host keeps it as the authority): "page" picks the page job.
  const request = messages.filter((m) => m.role === "user").map((m) => String(m.content)).join(" ");
  const site = /\bpage\b/i.test(request);
  if (site) {
    if (write) steps.push({ name: write, arguments: { path: "index.html", content: "<!doctype html><title>Greeting</title><h1>Hello from the test engine</h1>\n" } });
    if (finish) steps.push({ name: finish, arguments: { summary: "index.html shows a greeting.", how_to_run: "open index.html" } });
  } else {
    if (write) steps.push({ name: write, arguments: { path: "hello.py", content: 'print("Hello from the test engine")\n' } });
    if (write && /\breadme\b/i.test(request)) steps.push({ name: write, arguments: { path: "README.md", content: "# Hello\n\nRun `python3 hello.py`.\n" } });
    if (run) steps.push({ name: run, arguments: { command: "python3 hello.py" } });
    if (finish) steps.push({ name: finish, arguments: { summary: "hello.py prints a greeting; it ran once with exit 0.", how_to_run: "python3 hello.py" } });
  }
  const call = steps[toolTurns];
  if (!call) return { pieces: [{ kind: "text", text: "The job is complete." }] };
  return { pieces: [{ kind: "text", text: "" }], call };
}

async function streamChat(req, res, body) {
  const slow = /\bslow\b/i.test(lastUser(body.messages ?? []));
  // Every engine call carries `earendel_job`; a chat turn is the one offered start_project.
  const isJob = !toolNames(body.tools).includes("start_project");
  const script = isJob ? jobScript(body) : chatScript(body);
  // The system message and the options, so a chat's Controls can be seen reaching the engine.
  const system = (body.messages ?? []).filter((m) => m.role === "system").map((m) => String(m.content ?? "")).join(" ¶ ");
  log(`chat model=${body.model} think=${JSON.stringify(body.think)} job=${isJob} tools=${toolNames(body.tools).join(",")} msgs=${(body.messages ?? []).length} -> ${script.call ? script.call.name : "text"} options=${JSON.stringify(body.options ?? {})} system=${JSON.stringify(system)}`);
  if (!isJob && /\bfail\b/i.test(lastUser(body.messages ?? []))) {
    res.writeHead(500, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: "test engine: asked to fail" }));
    return;
  }
  res.writeHead(200, { "Content-Type": "application/x-ndjson" });
  let closed = false;
  req.on("close", () => (closed = true));
  res.on("close", () => (closed = true));
  const delay = slow ? 380 : script.burst ? 2 : 25;
  let count = 0;
  const frame = (message) => res.write(JSON.stringify({ model: body.model, created_at: new Date().toISOString(), message: { role: "assistant", content: "", ...message }, done: false }) + "\n");
  for (const piece of script.pieces) {
    for (const chunk of words(piece.text)) {
      if (closed) return log("closed by the host (stop)");
      frame(piece.kind === "thinking" ? { thinking: chunk } : { content: chunk });
      count++;
      await sleep(delay);
    }
  }
  if (script.call) frame({ tool_calls: [{ function: { name: script.call.name, arguments: script.call.arguments } }] });
  res.end(JSON.stringify({ model: body.model, created_at: new Date().toISOString(), message: { role: "assistant", content: "" }, done: true, done_reason: "stop", prompt_eval_count: 420, eval_count: count, eval_duration: count * delay * 1e6, prompt_eval_duration: 2e8, total_duration: (count * delay + 200) * 1e6 }) + "\n");
}

const server = http.createServer(async (req, res) => {
  let raw = "";
  req.on("data", (c) => (raw += c));
  await new Promise((r) => req.on("end", r));
  let body = {};
  try {
    body = raw ? JSON.parse(raw) : {};
  } catch {
    body = {};
  }
  const url = req.url ?? "";
  if (req.method === "GET" && url.startsWith("/api/tags")) {
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ models: MODELS.map((name) => ({ name, model: name, size: 1, details: { family: "test" } })) }));
  }
  if (url.startsWith("/api/ps")) {
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ models: [] }));
  }
  if (url.startsWith("/api/show")) {
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ model_info: { "general.architecture": "test", "test.context_length": 262144 }, capabilities: ["completion", "tools", "thinking"] }));
  }
  // The engine's voice (whisper.cpp and Kokoro): a fixed transcript and a short silent WAV. A file
  // `<log>.voice-refuse` beside the log makes both refuse as the engine does, in words; `<log>.transcripts`
  // (one per line) gives each transcription the next line; `<log>.voice-seconds` makes each sentence's
  // audio that long, a soft tone, so a call can be spoken over.
  if (req.method === "POST" && url.startsWith("/v1/audio/")) {
    const refuse = logFile && fs.existsSync(`${logFile}.voice-refuse`);
    if (url.startsWith("/v1/audio/transcriptions")) {
      const type = /Content-Type: ([^\r\n]+)/.exec(raw.split("name=\"file\"")[1] ?? "")?.[1] ?? "?";
      const language = /name="language"\r\n\r\n([^\r\n]*)/.exec(raw)?.[1] ?? "none";
      log(`transcribe type=${type} bytes=${raw.length} language=${language}${refuse ? " refused" : ""}`);
      if (refuse) {
        res.writeHead(503, { "Content-Type": "application/json" });
        return res.end(JSON.stringify({ error: { message: "Dictation is still downloading (40%)." } }));
      }
      res.writeHead(200, { "Content-Type": "application/json" });
      const lines = logFile && fs.existsSync(`${logFile}.transcripts`) ? fs.readFileSync(`${logFile}.transcripts`, "utf8").split("\n").filter(Boolean) : [];
      const text = lines.length ? lines[transcribed++ % lines.length] : (process.env.FAKE_TRANSCRIPT ?? "Hello from the test microphone.");
      return res.end(JSON.stringify({ text }));
    }
    if (url.startsWith("/v1/audio/speech")) {
      log(`speak ${JSON.stringify(body.input ?? "").slice(0, 80)}${refuse ? " refused" : ""}`);
      if (refuse) {
        res.writeHead(503, { "Content-Type": "application/json" });
        return res.end(JSON.stringify({ error: { message: "Read Aloud's voice is still downloading (40%)." } }));
      }
      // 0.3 s of silence (or `<log>.voice-seconds` of a soft tone), 16 kHz mono 16-bit.
      const seconds = logFile && fs.existsSync(`${logFile}.voice-seconds`) ? Number(fs.readFileSync(`${logFile}.voice-seconds`, "utf8")) || 0.3 : 0;
      const samples = seconds ? Math.round(seconds * 16000) : 4800;
      const wav = Buffer.alloc(44 + samples * 2);
      if (seconds) for (let i = 0; i < samples; i++) wav.writeInt16LE(Math.round(3000 * Math.sin((2 * Math.PI * 330 * i) / 16000)), 44 + i * 2);
      wav.write("RIFF", 0);
      wav.writeUInt32LE(36 + samples * 2, 4);
      wav.write("WAVEfmt ", 8);
      wav.writeUInt32LE(16, 16);
      wav.writeUInt16LE(1, 20);
      wav.writeUInt16LE(1, 22);
      wav.writeUInt32LE(16000, 24);
      wav.writeUInt32LE(32000, 28);
      wav.writeUInt16LE(2, 32);
      wav.writeUInt16LE(16, 34);
      wav.write("data", 36);
      wav.writeUInt32LE(samples * 2, 40);
      res.writeHead(200, { "Content-Type": "audio/wav" });
      return res.end(wav);
    }
  }
  // The engine's rows for Arc's levels (protocol 1.25.0 names each by the model it holds) and their own
  // reasoning levels, as the real engine's /earendel/downloads and /earendel/reasoning give them.
  if (req.method === "GET" && url.startsWith("/earendel/downloads")) {
    const row = (name, label, role, title) => ({ name, label, role, title, quant: "Q8_0", state: "downloaded", usable: true });
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ models: [row("qwen3.5:9b", "Arc Light", "light", "Gemma 4 E4B"), row("qwen3.8:27b", "Arc Medium", "medium", "Qwen3.8 27B"), row("qwen3.6:35b-coding", "Arc Heavy", "heavy", "Inkling 2 Mini")] }));
  }
  if (req.method === "GET" && url.startsWith("/earendel/reasoning")) {
    const l = (id, en, hint_en) => ({ id, en, it: en, hint_en, hint_it: hint_en });
    const off = l("spento", "Off", "answers at once");
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ models: {
      "qwen3.5:9b": { title: "Gemma 4 E4B", job_default: "spento", levels: [off, l("acceso", "On", "thinks as long as it needs")] },
      "qwen3.8:27b": { title: "Qwen3.8 27B", job_default: "medium", levels: [off, l("low", "Low", "a short thought"), l("medium", "Medium", "thinks it through"), l("xhigh", "Extra high", "thinks longest")] },
      "qwen3.6:35b-coding": { title: "Inkling 2 Mini", job_default: "medium", levels: [l("spento", "Minimal", "still reasons a little"), l("low", "Low", "a short thought"), l("medium", "Medium", "thinks it through"), l("high", "High", "thinks long"), l("max", "Max", "thinks longest")] },
    } }));
  }
  if (url.startsWith("/api/version")) {
    res.writeHead(200, { "Content-Type": "application/json" });
    return res.end(JSON.stringify({ version: "0.0.0-test" }));
  }
  if (req.method === "POST" && url.startsWith("/api/chat")) return streamChat(req, res, body);
  log(`unhandled ${req.method} ${url}`);
  res.writeHead(404, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ error: "not in the test engine" }));
});

server.listen(port, "127.0.0.1", () => log(`listening on ${port}`));

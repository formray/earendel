#!/usr/bin/env python3
"""One-shot rows per reasoning level (the model comparison table of 2026-11-29, ported from
output/ragionamento-2026-11-29/levels.py with its paths made arguments).

One llama-server for one model; the level is set per request (`chat_template_kwargs`, and any other request
field), so every level of a task runs on the same loaded model. Each answer is streamed to record the time to
the first reasoning and the first answer token; the longest code block is written as the task's file and the
task's hidden verifier judges it. The model sees the task's request and a fixed system line, never the
verifier. Order is task-major, so a series cut short stays balanced. A (label, task, level) already in the
results is skipped, so a run resumes.

usage: oneshot.py <label> <model.gguf> --model-name NAME --tasks a,b --levels 'off={...};high={...}'
         [--server PATH] [--draft-head mtp.gguf --mtp] [--ctx N] [--ubatch N] [--sampling JSON] [--out DIR]
A level is `name={json}`: `chat_template_kwargs` goes to the template, any other key into the request
(Qwen4: `off={"chat_template_kwargs": {"reasoning_effort": "off"}}`).
"""
import argparse, json, os, re, signal, subprocess, sys, threading, time, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SERVER = "/Applications/Earendel.app/Contents/Resources/llama.cpp/llama-server"
DEFAULT_TASKS = ("hw-sensor-frames-python,ml-kmeans-python,sw-timesheet-hours-python,sw-kv-http-node,"
                 "hw-can-dbc-decode-node,sys-job-dag-python,ml-decision-tree-python,sw-ini-to-json-python")
PORT = 47391
SYSTEM = ("Sei uno sviluppatore esperto. Scrivi il programma richiesto completo e funzionante. "
          "Rispondi con il contenuto integrale del file {name} in un unico blocco di codice, senza omissioni.")
MAX_TOKENS = 32768


def call(path, body=None, timeout=60):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", data=data, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())


def healthy():
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=2) as r:
            return r.status == 200
    except Exception:
        return False


def machine():
    """Load, swap and memory pressure: a row measured on a busy Mac is marked by these, not dropped."""
    stat = subprocess.check_output(["vm_stat"], text=True)
    cnt = {k.lower(): int(re.search(rf"{k}:\s+(\d+)", stat)[1]) for k in ("Swapins", "Swapouts")}
    swap = subprocess.check_output(["sysctl", "-n", "vm.swapusage"], text=True)
    lvl = subprocess.check_output(["sysctl", "-n", "kern.memorystatus_vm_pressure_level", "kern.memorystatus_level"], text=True).split()
    return {"load1": round(os.getloadavg()[0], 1), "swap_used_mib": float(re.search(r"used = ([0-9.]+)M", swap)[1]),
            "pressure_level": int(lvl[0]), "memfree_pct": int(lvl[1]), **cnt}


def parse_level(spec):
    """`name={json}` → (name, template kwargs, other request fields)."""
    name, _, js = spec.partition("=")
    body = json.loads(js) if js else {}
    kwargs = body.pop("chat_template_kwargs", {})
    return name.strip(), kwargs, body


def code_of(text):
    """The longest fenced code block of an answer, or None."""
    blocks = re.findall(r"```[^\n]*\n(.*?)```", text, re.S)
    return max(blocks, key=len) if blocks else None


def verdict_of(returncode, stdout):
    """The hidden verifier's PASS:/FAIL: lines and exit code → pass, fail or an error."""
    lines = stdout.splitlines()
    fails = [l for l in lines if l.startswith("FAIL: ")]
    passes = [l for l in lines if l.startswith("PASS: ")]
    if returncode == 0 and passes and not fails:
        return "pass", passes[-1][:400]
    if returncode == 1 and fails:
        return "fail", "; ".join(fails)[:400]
    return f"error exit {returncode}", ""


def stream(body, cap_s):
    body = {**body, "stream": True, "stream_options": {"include_usage": True}}
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/chat/completions", data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    content, reasoning, finish, timings = [], [], None, {}
    t0 = time.monotonic(); first_r = first_c = None
    with urllib.request.urlopen(req, timeout=300) as r:
        for raw in r:
            if time.monotonic() - t0 > cap_s:
                finish = "cap"; break
            line = raw.decode(errors="replace").strip()
            if not line.startswith("data: ") or line == "data: [DONE]":
                continue
            ev = json.loads(line[6:])
            timings = ev.get("timings") or timings
            for ch in ev.get("choices", []):
                d = ch.get("delta", {})
                if d.get("reasoning_content"):
                    reasoning.append(d["reasoning_content"]); first_r = first_r or time.monotonic() - t0
                if d.get("content"):
                    content.append(d["content"])
                    if first_c is None and d["content"].strip():
                        first_c = time.monotonic() - t0
                if ch.get("finish_reason"):
                    finish = ch["finish_reason"]
    return "".join(content), "".join(reasoning), finish, timings, first_r, first_c


def verify(tdir, task, project, keep):
    verifier = tdir / (task.get("verifier") or {"real": "verify_real.py", "hidden": "verify.py"}[task["kind"]])
    try:
        done = subprocess.run([sys.executable, "-B", str(verifier), str(project), "--keep", str(keep)],
                              capture_output=True, text=True, timeout=900, cwd=keep)
    except subprocess.TimeoutExpired:
        return "error timeout", ""
    (keep / "verifier.log").write_text(done.stdout + "\n--- stderr\n" + done.stderr)
    verdict, summary = verdict_of(done.returncode, done.stdout)
    if verdict.startswith("error"):
        summary = ((done.stderr.strip().splitlines() or [""])[-1])[:400]
    return verdict, summary


def done_keys(results):
    seen = set()
    if results.exists():
        for raw in results.read_text().splitlines():
            r = json.loads(raw)
            if r.get("valid", True):
                seen.add((r["label"], r["task"], r["level"]))
    return seen


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("label"); p.add_argument("model")
    p.add_argument("--model-name", required=True)
    p.add_argument("--tasks", default=DEFAULT_TASKS); p.add_argument("--levels", required=True)
    p.add_argument("--server", default=DEFAULT_SERVER)
    p.add_argument("--mtp", action="store_true"); p.add_argument("--draft-head")
    p.add_argument("--ctx", type=int, default=262144); p.add_argument("--ubatch", type=int, default=512)
    p.add_argument("--sampling", default="{}"); p.add_argument("--cap-s", type=float, default=2400)
    p.add_argument("--quant", default="Q8_0"); p.add_argument("--max-tokens", type=int, default=MAX_TOKENS)
    p.add_argument("--out", default=str(ROOT / "output" / "reasoning-table"))
    a = p.parse_args()
    out_root = Path(a.out); out_root.mkdir(parents=True, exist_ok=True)
    results = out_root / "results.jsonl"
    seen = done_keys(results)
    levels = [parse_level(s) for s in a.levels.split(";") if s.strip()]
    todo = [(t, lv) for t in a.tasks.split(",") for lv in levels if (a.label, t, lv[0]) not in seen]
    if not todo:
        print("nothing to do"); return
    out = out_root / "runs" / a.label; out.mkdir(parents=True, exist_ok=True)
    args = [a.server, "-m", a.model, "--host", "127.0.0.1", "--port", str(PORT), "-np", "1", "-b", "512", "-ub", str(a.ubatch),
            "-fa", "auto", "--jinja", "--reasoning-format", "deepseek", "-c", str(a.ctx), "-ctk", "q8_0", "-ctv", "q8_0",
            "--cache-ram", "0", "--no-webui", "--offline", "-ngl", "999"]
    if a.draft_head:
        args += ["--spec-draft-model", a.draft_head]
    if a.mtp:
        args += ["--spec-type", "draft-mtp", "--spec-draft-n-max", "2", "--spec-draft-backend-sampling"]
    print(json.dumps({"event": "load", "label": a.label, "machine": machine(), "args": args}), flush=True)
    proc = subprocess.Popen(args, stdout=open(out / "server.log", "a"), stderr=subprocess.STDOUT)
    try:
        t = time.monotonic()
        while not healthy():
            if proc.poll() is not None:
                raise SystemExit(f"llama-server exited: read {out / 'server.log'}")
            time.sleep(1)
        print(json.dumps({"event": "loaded", "load_s": round(time.monotonic() - t, 1)}), flush=True)
        for tid, (level, kwargs, extra) in todo:
            tdir = ROOT / "bench/tasks" / tid
            task = json.loads((tdir / "task.json").read_text())
            name = sorted(os.listdir(tdir / "reference/good"))[0]
            msgs = [{"role": "system", "content": SYSTEM.format(name=name)}, {"role": "user", "content": (tdir / "request.txt").read_text()}]
            body = {"messages": msgs, "max_tokens": a.max_tokens, "chat_template_kwargs": kwargs, **extra, **json.loads(a.sampling)}
            rendered = call("/apply-template", {"messages": msgs, "chat_template_kwargs": kwargs})["prompt"]
            start = machine(); peak = {"max_load1": start["load1"]}; stop = [False]

            def sample():
                while not stop[0]:
                    peak["max_load1"] = max(peak["max_load1"], round(os.getloadavg()[0], 1)); time.sleep(5)
            threading.Thread(target=sample, daemon=True).start()
            t0 = time.monotonic()
            try:
                content, reasoning, finish, timings, first_r, first_c = stream(body, a.cap_s)
            except Exception as e:
                content, reasoning, finish, timings, first_r, first_c = "", "", f"error: {e}", {}, None, None
            wall = round(time.monotonic() - t0, 1)
            stop[0] = True
            end = machine()
            think_tok = len(call("/tokenize", {"content": reasoning})["tokens"]) if reasoning else 0
            ans_tok = len(call("/tokenize", {"content": content})["tokens"]) if content else 0
            tout = out / tid / level; project = tout / "project"; keep = tout / "verifier"
            project.mkdir(parents=True, exist_ok=True); keep.mkdir(exist_ok=True)
            (tout / "answer.md").write_text(content); (tout / "reasoning.md").write_text(reasoning)
            code = code_of(content) if finish != "cap" else None
            if code:
                (project / name).write_text(code)
                verdict, summary = verify(tdir, task, project, keep)
            elif finish == "cap":
                verdict, summary = "incomplete cap", f"stopped at {a.cap_s:.0f} s"
            else:
                verdict, summary = "fail", "no code block in the answer"
            tok_s = timings.get("predicted_per_second")
            row = {"label": a.label, "model": a.model_name, "quant": a.quant, "task": tid, "level": level,
                   "sent": {"chat_template_kwargs": kwargs, **extra, "max_tokens": a.max_tokens},
                   "template_received": rendered[-400:], "verdict": verdict, "summary": summary, "finish": finish,
                   "wall_s": wall, "first_reasoning_s": round(first_r, 1) if first_r else None,
                   "first_answer_s": round(first_c, 1) if first_c else None,
                   "thinking_tokens": think_tok, "answer_tokens": ans_tok, "predicted_n": timings.get("predicted_n"),
                   "prompt_n": timings.get("prompt_n"), "tok_s": round(tok_s, 1) if tok_s else None,
                   "start": start, "end": end, "max_load1": peak["max_load1"],
                   "swapins_during": end["swapins"] - start["swapins"], "mtp": a.mtp, "ctx": a.ctx,
                   "sampling": json.loads(a.sampling), "server": a.server, "time": time.strftime("%Y-%m-%dT%H:%M:%S")}
            print(json.dumps(row, ensure_ascii=False), flush=True)
            with open(results, "a") as f:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(30)
        except subprocess.TimeoutExpired:
            proc.kill()
        print(json.dumps({"event": "stopped"}), flush=True)


if __name__ == "__main__":
    main()

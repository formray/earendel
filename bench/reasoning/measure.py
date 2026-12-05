#!/usr/bin/env python3
"""One model alone on llama-server (ported from output/ragionamento-2026-11-29/measure.py, paths as arguments):
memory at its context (growth of the Mac's wired memory at load, and llama-server's own breakdown lines),
reading speed on a prompt of about 20K tokens, and, at each reasoning level given, the time to the first
reasoning and answer tokens, thinking tokens and writing speed on a short coding question. Appends one line to
<out>/measures.jsonl.

usage: measure.py <label> <model.gguf> --levels 'name={json};name={json}' [--ctx N] [--ubatch N]
         [--server PATH] [--draft-head mtp.gguf --mtp] [--sampling JSON] [--out DIR]
For a split GGUF give the first part; `file_gb` counts every part.
"""
import argparse, json, os, re, signal, subprocess, time, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SERVER = "/Applications/Earendel.app/Contents/Resources/llama.cpp/llama-server"
PORT = 47392
QUESTION = "Write a Python function that returns the n-th Fibonacci number iteratively, then explain it in two sentences."


def call(path, body=None, timeout=1800):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())


def wired_gb():
    stat = subprocess.check_output(["vm_stat"], text=True)
    page = int(re.search(r"page size of (\d+)", stat)[1])
    return int(re.search(r"Pages wired down:\s+(\d+)", stat)[1]) * page / 1e9


def machine():
    swap = subprocess.check_output(["sysctl", "-n", "vm.swapusage"], text=True)
    lvl = subprocess.check_output(["sysctl", "-n", "kern.memorystatus_vm_pressure_level", "kern.memorystatus_level"], text=True).split()
    return {"load1": round(os.getloadavg()[0], 1), "swap_used_mib": float(re.search(r"used = ([0-9.]+)M", swap)[1]),
            "pressure_level": int(lvl[0]), "memfree_pct": int(lvl[1]), "wired_gb": round(wired_gb(), 2)}


def split_parts(model):
    """Every file of a model: itself, or all parts of a split GGUF named `-00001-of-0000N.gguf`."""
    m = re.search(r"^(.*)-00001-of-(\d{5})\.gguf$", str(model))
    if not m:
        return [Path(model)]
    count = int(m[2])
    return [Path(f"{m[1]}-{i:05d}-of-{count:05d}.gguf") for i in range(1, count + 1)]


def first_token(body):
    body = {**body, "stream": True}
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/chat/completions", data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    t0 = time.monotonic(); first_r = first_c = None; reasoning = []; content = []; timings = {}
    with urllib.request.urlopen(req, timeout=1800) as r:
        for raw in r:
            line = raw.decode(errors="replace").strip()
            if not line.startswith("data: ") or line == "data: [DONE]":
                continue
            ev = json.loads(line[6:]); timings = ev.get("timings") or timings
            for ch in ev.get("choices", []):
                d = ch.get("delta", {})
                if d.get("reasoning_content"):
                    reasoning.append(d["reasoning_content"]); first_r = first_r or time.monotonic() - t0
                if d.get("content"):
                    content.append(d["content"])
                    if first_c is None and d["content"].strip():
                        first_c = time.monotonic() - t0
    return {"first_reasoning_s": round(first_r, 2) if first_r else None, "first_answer_s": round(first_c, 2) if first_c else None,
            "total_s": round(time.monotonic() - t0, 2), "thinking_tokens": len(call("/tokenize", {"content": "".join(reasoning)})["tokens"]) if reasoning else 0,
            "answer_tokens": len(call("/tokenize", {"content": "".join(content)})["tokens"]) if content else 0,
            "tok_s": round(timings.get("predicted_per_second") or 0, 1),
            "draft_n": timings.get("draft_n"), "draft_n_accepted": timings.get("draft_n_accepted"),
            "answer_head": "".join(content)[:160]}


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("label"); p.add_argument("model")
    p.add_argument("--ctx", type=int, default=262144); p.add_argument("--levels", required=True)
    p.add_argument("--server", default=DEFAULT_SERVER)
    p.add_argument("--mtp", action="store_true"); p.add_argument("--draft-head"); p.add_argument("--ubatch", type=int, default=512)
    p.add_argument("--sampling", default="{}"); p.add_argument("--no-mmap", action="store_true")
    p.add_argument("--out", default=str(ROOT / "output" / "reasoning-table"))
    a = p.parse_args()
    out_root = Path(a.out)
    out = out_root / "runs" / ("measure-" + a.label); out.mkdir(parents=True, exist_ok=True)
    args = [a.server, "-m", a.model, "--host", "127.0.0.1", "--port", str(PORT), "-np", "1", "-b", "512", "-ub", str(a.ubatch),
            "-fa", "auto", "--jinja", "--reasoning-format", "deepseek", "-c", str(a.ctx), "-ctk", "q8_0", "-ctv", "q8_0",
            "--cache-ram", "0", "--no-webui", "--offline", "-ngl", "999"]
    if a.no_mmap:
        args += ["-lm", "none"]
    if a.draft_head:
        args += ["--spec-draft-model", a.draft_head]
    if a.mtp:
        args += ["--spec-type", "draft-mtp", "--spec-draft-n-max", "2", "--spec-draft-backend-sampling"]
    before = machine(); t = time.monotonic()
    log = open(out / "server.log", "w")
    proc = subprocess.Popen(args, stdout=log, stderr=subprocess.STDOUT)
    row = {"label": a.label, "model": a.model, "file_gb": round(sum(f.stat().st_size for f in split_parts(a.model)) / 1e9, 2),
           "ctx": a.ctx, "ubatch": a.ubatch, "mtp": a.mtp or bool(a.draft_head), "no_mmap": a.no_mmap, "server": a.server,
           "before": before, "time": time.strftime("%Y-%m-%dT%H:%M:%S")}
    try:
        while True:
            if proc.poll() is not None:
                row["error"] = "server exited: " + (out / "server.log").read_text()[-1500:]
                break
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=2) as r:
                    if r.status == 200:
                        break
            except Exception:
                pass
            time.sleep(1)
        if "error" not in row:
            row["load_s"] = round(time.monotonic() - t, 1)
            time.sleep(3)
            row["loaded"] = machine(); row["wired_delta_gb"] = round(row["loaded"]["wired_gb"] - before["wired_gb"], 2)
            sampling = json.loads(a.sampling)
            # Reading: about 20K tokens of the repository's own docs, 16 tokens out, no template variables
            # (a family that raises on an unknown one is not sent any).
            text = (ROOT / "docs/LEARNINGS.md").read_text()
            ids = call("/tokenize", {"content": text})["tokens"]
            text = call("/detokenize", {"tokens": ids[:20000]})["content"]
            r = call("/v1/chat/completions", {"messages": [{"role": "user", "content": text + "\n\nIn one line: what is this document?"}],
                                              "max_tokens": 16, **sampling})
            row["read"] = {"prompt_n": r["timings"]["prompt_n"], "prompt_tok_s": round(r["timings"]["prompt_per_second"], 1)}
            row["after_read"] = machine()
            row["levels"] = {}
            for spec in a.levels.split(";"):
                name, js = spec.split("=", 1); js = json.loads(js)
                body = {"messages": [{"role": "user", "content": QUESTION}], "max_tokens": 8192, **js, **sampling}
                try:
                    row["levels"][name] = {"sent": js, **first_token(body)}
                except Exception as e:
                    row["levels"][name] = {"sent": js, "error": str(e)[:300]}
            row["end"] = machine()
            bd = [l for l in (out / "server.log").read_text().splitlines() if "memory_breakdown" in l or ("MTL0" in l and "|" in l)]
            row["server_memory_lines"] = bd[-6:]
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(30)
        except subprocess.TimeoutExpired:
            proc.kill()
    print(json.dumps(row, ensure_ascii=False), flush=True)
    out_root.mkdir(parents=True, exist_ok=True)
    with open(out_root / "measures.jsonl", "a") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()

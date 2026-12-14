#!/usr/bin/env python3
"""Run the November acceptance inventory against an already-running Earendel."""

from __future__ import annotations

import argparse
import datetime
import getpass
import pathlib
import hashlib
import json
import mimetypes
import os
import queue
import re
import shutil
import socket
import stat
import threading
import time
import urllib.error
import urllib.request
import uuid
import zipfile
from pathlib import Path, PurePosixPath

import socketio
from acceptance_cases import CASES
from acceptance_program import exercise
from acceptance_verify import require, verify

HERE = Path(__file__).resolve().parent
PROGRAMS = {"rust", "node", "python"}
EXTENSIONS = {"jpeg": ["jpg", "jpeg"], "sqlite": ["db", "sqlite", "sqlite3"], "html": ["html", "htm"]}
MODEL = "qwen3.6:35b-coding"


def visible(text):
    return re.sub(r"<details\b[^>]*>.*?</details>", "", text, flags=re.I | re.S).strip()


def answer_shape(text, lang):
    label = "What Arc did" if lang == "en" else "Cosa ha fatto Arc"
    body = visible(text)
    findings = []
    if re.search(r'<details\b[^>]*(?:\bopen\b|type=["\']tool_calls)', text, re.I):
        findings.append("Expanded detail or tool card in job answer")
    if len(re.findall(r"(?im)^(?:<summary>)?" + label + r"(?=\s*·|</summary>|$)", text)) != 1:
        findings.append("Expected exactly one job summary in the request language")
    body = re.sub(r"(?im)^" + label + r".*$", "", body).strip()
    result = (
        r"(?:Done|Created|I (?:made|created|stopped|could not)|The |Here |Completed|Updated|Built|Saved|Finished|I[’']ve )"
        if lang == "en"
        else r"(?:Fatto|Creat[oa]|Ho |Mi sono fermat|Non (?:sono|ho)|Il |La |Ecco|Completat|Aggiornat|Salvat)"
    )
    if not re.match(result, body, re.I):
        findings.append("Opening does not report a result in the request language")
    if re.search(
        r"(?im)^\s*(?:INPUT\b|OUTPUT\b|Traceback\b|View Result from |\$ |\+\+\+ |--- a/|\{\s*\"(?:stdout|sha256)\"|<details[^>]*type=\"tool)",
        body,
    ):
        findings.append("Raw tool output in visible answer")
    other = (
        r"\b(?:the|and|with|from|you|this|that|was|your)\b"
        if lang == "it"
        else r"\b(?:che|con|nella|dal|puoi|questo|sono|per|del|della)\b"
    )
    prose = re.sub(r"`[^`]*`|https?://\S+", "", body)
    if len(re.findall(other, prose, re.I)) >= 3:
        findings.append("Visible sentences contain the other language")
    if len(re.findall(r"[.!?]+(?=\s|$)", body)) > 5:
        findings.append("More than five visible sentences")
    return findings


def message_text(message):
    parts = [
        part.get("text", "")
        for item in message.get("output") or []
        if item.get("type") == "message"
        for part in item.get("content") or []
        if part.get("type") == "output_text"
    ]
    return "".join(parts) or message.get("content") or ""


def choose_cases(cases, only, language, start):
    ids = [c["id"] for c in cases]
    requested = set(only.split(",")) if only else set(ids)
    require(requested <= set(ids), f"Unknown case IDs: {requested - set(ids)}")
    require(start is None or start in ids, f"Unknown starting case {start}")
    return [
        (c, lang)
        for c in cases[ids.index(start) if start else 0 :]
        if c["id"] in requested
        for lang in (["en", "it"] if language == "both" else [language])
    ]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError("Unexpected HTTP redirect from local service")


def component(value):
    require(isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_-]+", value), "Invalid service identifier")
    return value


def relative(value):
    parts = PurePosixPath(value)
    require(
        value
        and not parts.is_absolute()
        and not any(s in {".", "..", ""} for s in value.split("/"))
        and "\\" not in value,
        f"Invalid delivered path {value!r}",
    )
    return Path(*parts.parts)


class Client:
    def __init__(self, host=47321, web=47322, interval=1):
        self.host = f"http://127.0.0.1:{host}"
        self.web = f"http://127.0.0.1:{web}"
        self.token = None
        self.window = str(uuid.uuid4())
        self.socket = socketio.Client(reconnection=True, websocket_extra_options={"origin": self.host})  # one Origin, the app's own window's: the chat refuses any other, and two
        self.watch = None
        self.first = None
        self.interval = interval
        self.socket.on("events", self.on_event)
        self.chats = {}
        self.open = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect()).open

    def call(self, path, body=None, *, web=False, raw=False, ctype="application/json", timeout=30):
        data = body if isinstance(body, bytes) else json.dumps(body).encode() if body is not None else None
        headers = {"Content-Type": ctype, "X-Earendel-Window": self.window}
        if self.token:
            headers["Authorization"] = "Bearer " + self.token
        req = urllib.request.Request((self.web if web else self.host) + path, data=data, headers=headers)
        with self.open(req, timeout=timeout) as response:
            payload = response.read()
        return payload if raw else json.loads(payload)

    def poll(self, path, title, started):
        # A busy Mac can miss a read deadline; never resubmit the turn or classify it
        # as dead from silence. A refused connection or an explicit upstream failure
        # is surfaced as evidence.
        while True:
            try:
                return self.call(path)
            except (TimeoutError, urllib.error.URLError) as exc:
                reason = getattr(exc, "reason", exc)
                if not isinstance(reason, (TimeoutError, socket.timeout)):
                    raise
                print(f"{title} · {int(time.monotonic() - started)}s · retrying {path}", flush=True)

    def on_event(self, event):
        if not self.watch or (event.get("chat_id"), event.get("message_id")) != self.watch:
            return
        packet = event.get("data") or {}
        if self.first is None and packet.get("type") == "chat:completion":
            data = packet.get("data") or {}
            choices = data.get("choices") or [{}]
            if visible(message_text(data) or (choices[0].get("delta") or {}).get("content") or ""):
                self.first = time.monotonic()

    def signin(self, email, password):
        self.token = self.call("/api/v1/auths/signin", {"email": email, "password": password}, web=True)[
            "token"
        ]
        self.connect()

    def use_session(self, token):
        """A session the app's own tool minted on this Mac (`earendel-setup session-token`): no password."""
        self.token = token.strip()
        self.connect()

    def connect(self):
        # The app's Open WebUI takes only the websocket transport (polling answers 400 «Invalid
        # transport», live 2026-11-30); the fixture server of the runner's own tests takes only polling.
        try:
            self.socket.connect(
                self.web, auth={"token": self.token}, socketio_path="ws/socket.io", transports=["websocket"]
            )
        except Exception:
            self.socket.connect(
                self.web, auth={"token": self.token}, socketio_path="ws/socket.io", transports=["polling"]
            )

    def upload(self, file):
        name = file.name
        mime = mimetypes.guess_type(name)[0] or "application/octet-stream"
        data = file.read_bytes()
        boundary = uuid.uuid4().hex
        parts = (
            (
                f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n'
                f"Content-Type: {mime}\r\n\r\n"
            ).encode()
            + data
            + f"\r\n--{boundary}--\r\n".encode()
        )
        ref = self.call("/api/v1/files/", parts, ctype="multipart/form-data; boundary=" + boundary)
        fid = component(ref["id"])
        return {
            "type": "file",
            "id": fid,
            "url": fid,
            "name": name,
            "status": "uploaded",
            "size": len(data),
            "content_type": mime,
            "context": "full",
            "file": ref,
        }

    def turn(self, title, prompt, files, model, record, chat_id=None):
        uid, aid = uuid.uuid4().hex, uuid.uuid4().hex
        now = int(time.time())
        user = {
            "id": uid,
            "role": "user",
            "content": prompt,
            "parentId": None,
            "childrenIds": [aid],
            "files": files,
            "timestamp": now,
            "models": [model],
        }
        reply = {
            "id": aid,
            "role": "assistant",
            "content": "",
            "parentId": uid,
            "childrenIds": [],
            "timestamp": now,
            "model": model,
            "modelIdx": 0,
            "done": False,
        }
        chat = {
            "title": title,
            "models": [model],
            "messages": [],
            "tags": [],
            "history": {"messages": {}, "currentId": None},
        }
        dialogue = []
        if chat_id:
            require(self.chats.get(chat_id) == title, "Chat does not belong to this case")
            chat = self.call("/api/v1/chats/" + chat_id)["chat"]
            parent = chat["history"]["currentId"]
            user["parentId"] = parent
            nodes = chat["history"]["messages"]
            nodes[parent]["childrenIds"].append(uid)
            while parent:
                node = nodes[parent]
                dialogue.append({"role": node["role"], "content": node["content"]})
                parent = node["parentId"]
            dialogue.reverse()
        dialogue.append({"role": "user", "content": prompt})
        chat["history"]["messages"].update({uid: user, aid: reply})
        chat["history"]["currentId"] = aid
        saved = self.call("/api/v1/chats/" + (chat_id or "new"), {"chat": chat})
        chat_id = component(chat_id or saved["id"])
        self.chats[chat_id] = title
        body = {
            "model": model,
            "session_id": self.socket.get_sid(),
            "stream": True,
            "messages": dialogue,
            "chat_id": chat_id,
            "id": aid,
            "parent_id": user["parentId"],
            "user_message": user,
            "files": files,
            "features": {},
            "params": {},
            "background_tasks": {
                "title_generation": False,
                "tags_generation": False,
                "follow_up_generation": False,
            },
        }
        started = time.monotonic()
        self.watch, self.first = (chat_id, aid), None
        record.update(chat=chat_id, message=aid, seconds_to_first_word=None, route=None, minutes=0)
        sent = queue.SimpleQueue()

        def submit():
            try:
                ack = self.call("/api/chat/completions", body, timeout=None)
                require(
                    not (isinstance(ack, dict) and (ack.get("error") or ack.get("status") is False)),
                    "Completion rejected",
                )
            except Exception as exc:
                sent.put(exc)

        threading.Thread(target=submit, daemon=True).start()
        next_notice = 0
        while True:
            elapsed = time.monotonic() - started
            record["minutes"] = round(elapsed / 60, 3)
            if not sent.empty():
                raise sent.get()
            stack = self.poll(f"/earendel/sessions/{chat_id}/stack", title, started)
            health = self.poll("/earendel/task-loop", title, started)
            if stack.get("active"):
                # Health omits IDs. Attribute a route only when the current chat is active
                # on both sides of a sample with exactly one turn.
                turns = health.get("turns", [])
                if (
                    len(turns) == 1
                    and turns[0].get("route")
                    and self.poll(f"/earendel/sessions/{chat_id}/stack", title, started).get("active")
                ):
                    record["route"] = turns[0]["route"]
            snapshot = self.poll("/api/v1/chats/" + chat_id, title, started)["chat"]["history"]["messages"][
                aid
            ]
            content = message_text(snapshot)
            if record["seconds_to_first_word"] is None and (self.first is not None or visible(content)):
                record["seconds_to_first_word"] = round((self.first or time.monotonic()) - started, 3)
                record["first_word_source"] = (
                    "chat event" if self.first is not None else "first observed chat poll"
                )
            if snapshot.get("error"):
                raise ValueError(f"Reply failed: {snapshot['error']}")
            if snapshot.get("done") is True:
                record["answer"] = content
                return chat_id, snapshot
            if elapsed >= next_notice:
                print(f"{title} · {int(elapsed)}s · {stack.get('step') or 'waiting for answer'}", flush=True)
                next_notice = elapsed + 15
                self.poll("/earendel/machine", title, started)  # 502 when the engine no longer answers
            time.sleep(self.interval)

    def recheck_empty(self, cid, aid):
        try:
            # Read the persisted turn directly from Open WebUI after the host's done signal.
            chat = self.call("/api/v1/chats/" + component(cid), web=True)["chat"]
            message = chat["history"]["messages"][aid]
            if message["role"] != "assistant" or message.get("done") is not True:
                raise ValueError("missing completed assistant turn")
            content = message_text(message)
            if not isinstance(content, str):
                raise ValueError("unrecognized saved text format")
            if content.strip() or message.get("files"):
                return message
            unknown = any(
                item.get("type") != "reasoning" and (
                    item.get("type") != "message" or
                    any(part.get("type") != "output_text" for part in item.get("content") or [])
                )
                for item in message.get("output") or []
            )
            if unknown:
                raise ValueError("unrecognized saved message parts")
        except Exception as exc:
            raise ValueError(f"Runner could not read the saved assistant message: {exc}") from exc
        raise ValueError("Saved assistant turn ended with no text or attachment")

    def download(self, cid, message, destination, requested_slug):
        downloads = []
        files = list(message.get("files") or [])
        known_ids = {f.get("id") for f in files}
        # The answer can link the source ZIP only inside its closed details.
        for name, fid in re.findall(
            r"\[([^]\n]+)\]\(/api/v1/files/([A-Za-z0-9_-]+)/content(?:\?[^)]*)?\)", message_text(message)
        ):
            if fid not in known_ids:
                files.append({"type": "file", "id": fid, "name": name})
                known_ids.add(fid)
        for index, file in enumerate(files):
            if file.get("type") != "file":
                continue
            name = relative(file["name"])
            require(len(name.parts) == 1, "Attachment filename contains directories")
            target = destination / "attachments" / str(index) / name
            target.parent.mkdir(parents=True)
            data = self.call("/api/v1/files/" + component(file["id"]) + "/content?attachment=true", raw=True)
            target.write_bytes(data)
            downloads.append(target)
        root = destination / "project"
        artifacts = self.call("/earendel/artifacts")["artifacts"]
        project = None
        for row in artifacts:
            if row.get("chat_id") != cid:
                continue
            project = row["project"]
            require(project == requested_slug, f"Host selected another project: {project}")
            target = root / relative(row["relative"])
            # /content serves previews only. Media and binaries come from the chat
            # attachment or its source ZIP; the receipt still identifies the project.
            if "preview" in row and row["preview"] is None:
                continue
            data = self.call("/earendel/artifacts/" + component(row["id"]) + "/content", raw=True)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as out:
                out.write(data)
            downloads.append(target)
        project_sources(downloads, root)
        return downloads, project


def project_sources(downloads, root):
    for archive in (p for p in downloads if p.name in {"progetto.zip", "project.zip", "sorgenti-incompleti.zip"}):
        with zipfile.ZipFile(archive) as bundle:
            for info in bundle.infolist():
                target = root / relative(info.filename.rstrip("/"))
                require(not stat.S_ISLNK(info.external_attr >> 16), "Link in source ZIP")
                if info.is_dir():
                    continue
                target.parent.mkdir(exist_ok=True, parents=True)
                if target.is_file():
                    with bundle.open(info) as src:
                        require(
                            hashlib.file_digest(src, "sha256").digest()
                            == hashlib.sha256(target.read_bytes()).digest(),
                            f"Artifact and source ZIP disagree for {info.filename}",
                        )
                else:
                    with bundle.open(info) as src, target.open("xb") as dst:
                        shutil.copyfileobj(src, dst)


def updated_files(before, after):
    original, changed = hashes(before), hashes(after)
    edited = sorted(k for k in original.keys() & changed.keys() if original[k] != changed[k])
    require(edited, "No earlier file changed in the same project")
    return edited


def hashes(folder):
    return {
        str(f.relative_to(folder)): hashlib.sha256(f.read_bytes()).hexdigest()
        for f in folder.rglob("*")
        if f.is_file()
    }


def check_delivery(case, entry, folder, downloads):
    kind = case["kind"]
    expect = case["expect"]
    if kind == "answer":
        return verify(kind, visible(entry["answer"]), expect)
    if kind == "applescript" and not downloads:
        match = re.search(r"```(?:applescript)?\s*\n(.*?)```", entry["answer"], re.I | re.S)
        require(match, "No AppleScript code in answer")
        artifact = folder / "answer.applescript"
        artifact.write_text(match[1])
        downloads.append(artifact)
    if kind in PROGRAMS:
        return exercise(kind, folder / "project", entry["answer"], expect, folder)
    extensions = EXTENSIONS.get(kind, [kind])
    candidates = [f for f in downloads if f.suffix.lower()[1:] in extensions]
    if not candidates:
        candidates = [
            f for f in (folder / "project").rglob("*") if f.is_file() and f.suffix.lower()[1:] in extensions
        ]
    require(candidates, f"No {kind} in attachments or delivered project")
    # A page can rely on sibling scripts or images. Use its complete delivery when
    # the standalone chip and a copy in the project have the same bytes.
    checks = []
    for candidate in candidates:
        use = candidate
        sibling = folder / "project" / candidate.name
        if kind == "html" and sibling.is_file() and sibling.read_bytes() == candidate.read_bytes():
            use = sibling
        checks.append({"file": str(candidate.relative_to(folder)), **verify(kind, use, expect)})
    return checks


def run_case(client, case, lang, folder, prefix, model):
    slug = f"{prefix}-{case['id'].lower()}-{lang}"
    entry = {
        "id": case["id"],
        "language": lang,
        "request": case[lang],
        "title": slug,
        "expected_route": case["route"],
        "status": "BLOCKING",
        "files": [],
        "evidence": {},
    }
    cid = None
    try:
        files = (
            [client.upload(HERE / "acceptance_material" / case["attachment"])] if "attachment" in case else []
        )
        prompt = case[lang]
        if "context_" + lang in case:
            prompt += "\n\n" + ("Reference: " if lang == "en" else "Riferimento: ") + case["context_" + lang]
        if "develop" in case["route"]:
            prompt += (
                "\n\n"
                + ("Use a project named " if lang == "en" else "Usa un progetto chiamato ")
                + slug
                + "."
            )
        if case["kind"] == "sh":
            prompt += (
                " Exercise the script only in a synthetic HOME inside this project, with sample Documents and Desktop."
                if lang == "en"
                else " Prova lo script solo con una HOME fittizia dentro il progetto, con cartelle Documents e Desktop di esempio."
            )
        stages = [("initial", prompt)]
        if "change_" + lang in case:
            stages.append(("change", case["change_" + lang]))
        minor = []
        entry["findings"] = minor
        for stage, text in stages:
            out = folder / stage
            out.mkdir(parents=True)
            row = {"sent": text}
            entry.setdefault("turns", []).append(row)
            cid, message = client.turn(slug, text, files if stage == "initial" else [], model, row, cid)
            entry.update({k: row[k] for k in ("route", "seconds_to_first_word", "minutes", "chat")})
            answer_file = out / "answer.md"
            answer_file.write_text(row["answer"])
            if not row["answer"].strip() and not message.get("files"):
                message = client.recheck_empty(cid, row["message"])
                row["answer"] = message_text(message)
                answer_file.write_text(row["answer"])
            if row["route"] == "develop":
                minor.extend(answer_shape(row["answer"], lang))
            downloads, project = client.download(cid, message, out, slug)
            entry["files"].extend(str(f.relative_to(folder)) for f in downloads)
            if stage == "change":
                require(
                    project == slug and entry.get("project") == slug,
                    "Same project not proven by both host receipts",
                )
                row["updated"] = updated_files(folder / "initial" / "project", out / "project")
            entry["project"] = project
            row["evidence"] = check_delivery(case, row, out, downloads)
            entry["evidence"][stage] = row["evidence"]
            require(row["route"] in case["route"], f"Expected {case['route']}, observed {row['route']}")
        entry.update(status="MINOR" if minor else "PASS", findings=minor)
    except Exception as exc:
        entry["error"] = f"{type(exc).__name__}: {exc}"
        if entry.get("turns"):
            entry.update(
                {
                    k: v
                    for k, v in entry["turns"][-1].items()
                    if k in {"route", "seconds_to_first_word", "minutes", "chat"}
                }
            )
    return entry


def report(folder, rows, chats):
    summary = " · ".join(f"{sum(r['status'] == s for r in rows)} {s}" for s in ("PASS", "MINOR", "BLOCKING"))
    (folder / "report.json").write_text(
        json.dumps({"summary": summary, "cases": rows, "chats": chats}, indent=2, ensure_ascii=False) + "\n"
    )
    lines = [
        "# Earendel acceptance",
        "",
        summary,
        "",
        "| Case | Language | Route | First word (s) | Minutes | Result | Files and evidence |",
        "|---|---|---|---:|---:|---|---|",
    ]
    for r in rows:
        desc = {
            "files": r.get("files"),
            "evidence": r.get("evidence"),
            "findings": r.get("findings"),
            "error": r.get("error"),
        }
        cell = json.dumps(desc, ensure_ascii=False).replace("<", r"\<").replace("|", r"\|").replace("\n", " ")
        lines.append(
            f"| {r['id']} | {r['language']} | {r.get('route')} | {r.get('seconds_to_first_word')} | {r.get('minutes')} | {r['status']} | {cell} |"
        )
    lines += ["", "## Created chats", ""] + [f"- {title} · {cid}" for cid, title in chats.items()]
    (folder / "report.md").write_text("\n".join(lines) + "\n")
    return summary


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--first-run", action="store_true", help="Observe first setup, then run a question, a file and a project")
    parser.add_argument("--only", help="Comma-separated case IDs")
    parser.add_argument("--from-case")
    parser.add_argument("--language", choices=["en", "it", "both"])
    parser.add_argument("--model")
    args = parser.parse_args(argv)
    try:
        inventory = CASES
        if args.first_run:
            from acceptance_first_run import first_cases, observe
            require(not (args.only or args.from_case), "--first-run runs its three fixed cases")
            inventory = first_cases()
        selection = choose_cases(inventory, args.only, args.language or ("it" if args.first_run else "both"), args.from_case)
        require(selection, "No cases selected")
    except ValueError as exc:
        parser.error(str(exc))
    prefix = "accept-" + datetime.datetime.now().strftime("%y%m%d") + "-" + uuid.uuid4().hex[:12]
    folder = args.output / prefix
    folder.mkdir(parents=True)
    client = Client()
    rows = []
    try:
        token_file = os.environ.get("EARENDEL_TEST_TOKEN_FILE")
        model = args.model or MODEL
        if args.first_run:
            working_model = observe(client, folder)
            model = args.model or working_model or MODEL
            client.connect()
        elif token_file:
            client.use_session(pathlib.Path(token_file).read_text())
        else:
            email = os.environ.get("EARENDEL_TEST_EMAIL") or input("Local test account email: ")
            password = os.environ.get("EARENDEL_TEST_PASSWORD") or getpass.getpass(
                "Local test account password: "
            )
            client.signin(email, password)
        for case, lang in selection:
            row = run_case(client, case, lang, folder / (case["id"] + "-" + lang), prefix, model)
            rows.append(row)
            print(case["id"], lang, row["status"], row.get("error", ""), flush=True)
            report(folder, rows, client.chats)
    except (EOFError, OSError, ValueError, socketio.exceptions.ConnectionError) as exc:
        rows.append({"id": "setup", "language": "—", "status": "BLOCKING", "error": str(exc)})
    finally:
        if client.socket.connected:
            client.socket.disconnect()
        print(report(folder, rows, client.chats), folder)
        for cid, title in client.chats.items():
            print(title, cid)
    return int(any(r["status"] == "BLOCKING" for r in rows))


if __name__ == "__main__":
    raise SystemExit(main())

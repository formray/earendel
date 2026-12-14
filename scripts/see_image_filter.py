"""
title: Vede le foto
author: Earendel
version: 0.2.0
description: Legge le foto allegate e le passa al modello della chat.
"""

import asyncio
import base64
import hashlib
import json
import os
import struct
import time
import urllib.error
import urllib.request

try:  # next to Open WebUI in the chat bundle, shared with context_budget (scripts/earendel_tabular.py)
    import earendel_tabular
except ImportError:
    earendel_tabular = None

# The native chat host supplies OLLAMA_BASE_URL. pin-chat-models records the engine's
# current port at startup. A zero override keeps the address supplied by the host.
ENGINE_PORT = 0


def _engine_url(given, port):
    given = (given or "").rstrip("/")
    if not port:
        return given
    if not given:
        return f"http://{'host.docker.internal' if os.path.exists('/.dockerenv') else '127.0.0.1'}:{port}"
    head, _, tail = given.rpartition(":")
    return f"{head}:{port}" if head.count("/") == 2 and tail.isdigit() else given


OLLAMA_URL = _engine_url(os.environ.get("OLLAMA_BASE_URL"), ENGINE_PORT)
# Arc's local levels. Since 2026-12-11 (founder) each loads its own image projector and gets the photo itself,
# on its message, in the request that answers (until then the images model qwen3-vl:8b described every photo).
# Any other model (a cloud one, a Workspace model, a level whose projector has not arrived) has its photo read
# first by Arc Light, so the picture stays on the Mac.
LEVELS = ("qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding")


def straight(model):
    """`model` gets the photos itself: one of Arc's levels the engine lists with its projector on disk."""
    return model in LEVELS and reads_pictures(model)


MARKER = "Foto allegata, letta sul Mac:"
FAILURES = {
    "tempo": "La foto non si è potuta leggere: tempo scaduto.",
    "ollama": "La foto non si è potuta leggere: il modello non risponde.",
    "risposta": "La foto non si è potuta leggere: risposta non valida.",
    "vuota": "La foto non si è potuta leggere: il modello non ha descritto nulla.",
    # Founder, 2026-12-11: no other model stands in; the module's name and size, and it comes by itself.
    "proiettore": "La foto non si è potuta leggere: per leggere le foto serve il modulo delle immagini di {}{}, che si scarica da sé appena c'è rete.",
    # Founder, 2026-12-11: with the Ollama engine photos are not read, and nothing is promised.
    "ollama_motore": "La foto non si è potuta leggere: con il motore Ollama Arc non legge le foto.",
}
MARKER_EN = "Photo attached, read on the Mac:"
DESCRIBE = "Descrivi con precisione ciò che si vede, incluso ogni testo. Solo i fatti visibili."
QUESTION = "Domanda a cui rispondere con quei fatti:"
# What this filter tells the model and the person in the English app (2026-11-29), keyed by its Italian.
ENGLISH = {
    MARKER: MARKER_EN,
    FAILURES["tempo"]: "The photo could not be read: time ran out.",
    FAILURES["ollama"]: "The photo could not be read: the model does not answer.",
    FAILURES["risposta"]: "The photo could not be read: invalid answer.",
    FAILURES["vuota"]: "The photo could not be read: the model described nothing.",
    FAILURES["proiettore"]: "The photo could not be read: reading photos needs the picture module of {}{}, which downloads by itself once there is a network.",
    FAILURES["ollama_motore"]: "The photo could not be read: with the Ollama engine Arc does not read photos.",
    DESCRIBE: "Describe precisely what can be seen, every text included. Only the visible facts.",
    QUESTION: "Question to answer with those facts:",
}


def see_english():
    """Earendel in English: EARENDEL_LANGUAGE, else the app's `language` file beside arc-settings.json;
    Italian without either (as the host's earendel_i18n)."""
    forced = os.environ.get("EARENDEL_LANGUAGE", "").strip()
    if forced in ("en", "it"):
        return forced == "en"
    settings = os.environ.get("EARENDEL_ARC_SETTINGS")
    if not settings:
        return False
    try:
        with open(os.path.join(os.path.dirname(settings), "language"), encoding="utf-8") as handle:
            return handle.read(16).strip() == "en"
    except OSError:
        return False


def say(text):
    """`text` in Earendel's language."""
    return ENGLISH.get(text, text) if see_english() else text


def read_already(message):
    """The message already carries a reading (either language's marker)."""
    said = text_of(message)
    return MARKER in said or MARKER_EN in said


class VisionError(Exception):
    def __init__(self, kind):
        super().__init__(kind)
        self.kind = kind


class Filter:
    async def inlet(
        self,
        body: dict,
        __user__=None,
        __metadata__=None,
        __chat_id__=None,
        __message_id__=None,
    ) -> dict:
        messages = body.get("messages") or []
        index = last_user_index(messages)
        if index is None:
            return body
        message = messages[index]
        images = collect_images(message)
        question = text_of(message).strip()
        meta = __metadata__ if isinstance(__metadata__, dict) else {}
        chat_id = __chat_id__ or meta.get("chat_id") or body.get("chat_id") or "-"
        message_id = __message_id__ or meta.get("message_id") or body.get("id") or "-"
        rid = f"{chat_id}:{message_id}"
        started = time.monotonic()
        model = str(body.get("model") or "")
        table = earendel_tabular is not None and earendel_tabular.is_table_turn(chat_id)
        # Rule b (2026-12-11): a level that reads pictures gets every photo on its message. Beside a table the
        # photo is still read first, so the table guard knows the figures it gave (gate A8).
        photos = any(isinstance(item, dict) and item.get("role") == "user" and collect_images(item) for item in messages)
        own = photos and straight(model)
        if own and not table:
            if images:
                quiet_search(body, question)
                trace(rid, "diretta", images, started)
            return body
        # Every user turn with a photo, not only the last: Open WebUI sends earlier turns again with
        # their photo and without the reading, and a model without a projector refuses the request
        # (HTTP 500, gate A3 2026-12-05). A turn read before reuses its reading (_READINGS).
        path = "-"
        for item in messages:
            if not isinstance(item, dict) or item.get("role") != "user":
                continue
            found = collect_images(item)
            if not found or read_already(item):
                continue
            reader = model if own else LEVELS[0]
            waited = model if model in LEVELS else LEVELS[0]
            description, how = await asyncio.to_thread(reading, found, text_of(item).strip(), reader, waited)
            attach(item, description)
            if table:
                # A photo beside a table: the table guard lets the answer quote the reading's figures
                # (gate A8 2026-12-05: the receipt's order number replaced the whole answer).
                earendel_tabular.remember_figures(chat_id, description)
            if item is message:
                path = how
        for item in messages:
            if isinstance(item, dict):
                strip_images(item)
        if images:
            quiet_search(body, question)
            trace(rid, path, images, started)
        return body


# Readings of photos already read in this chat process, by the photos and the question: a follow-up
# question sends the earlier photo again, and reading it again took 12-23 s (gate 2026-12-05).
_READINGS: dict = {}
_READINGS_MAX = 64


def missing_module(model: str) -> str:
    """The sentence when no model can read the photo yet: `model`'s picture module, with its title and size
    from the engine's `/earendel/downloads` when it gives them."""
    title, size = model, ""
    try:
        with urllib.request.urlopen(f"{OLLAMA_URL}/earendel/downloads", timeout=3) as response:
            rows = json.loads(response.read().decode()).get("models") or []
        row = next((r for r in rows if isinstance(r, dict) and r.get("name") == model), {})
        title = row.get("title") or model
        if isinstance(row.get("projector_bytes"), int) and row["projector_bytes"] > 0:
            size = f" ({round(row['projector_bytes'] / 1e6)} MB)"
    except urllib.error.HTTPError as error:
        # Ollama itself (model-engine.json): no such page, and no module arrives by itself.
        if error.code == 404:
            return say(FAILURES["ollama_motore"])
    except Exception:
        pass
    return say(FAILURES["proiettore"]).format(title, size)


def reading(images: list[str], question: str, model: str, waited: str = "") -> tuple[str, str]:
    """The reading of `images` for `question` by `model` and how it was had: «fallback» read now, «memoria»
    reused, «errore» when the reading failed (the failure's sentence is the reading, never kept). `waited`: the
    level whose module is named when nobody can read the photo yet (`model` when not given)."""
    key = hashlib.sha256("\n".join([question, say(DESCRIBE), *images]).encode()).hexdigest()
    if key in _READINGS:
        return _READINGS[key], "memoria"
    try:
        description = describe(images, question, model)
    except VisionError as error:
        if error.kind == "proiettore":
            return missing_module(waited or model), "errore"
        return say(FAILURES.get(error.kind, FAILURES["ollama"])), "errore"
    if len(_READINGS) >= _READINGS_MAX:
        _READINGS.pop(next(iter(_READINGS)))
    _READINGS[key] = description
    return description, "fallback"


def wants_search(question: str) -> bool:
    lowered = question.lower()
    return any(word in lowered for word in ("cerca", "search", "internet", "sul web"))


def quiet_search(body: dict, question: str) -> None:
    """A picture is not a reason to search. A request to search still searches."""
    if wants_search(question):
        return
    features = body.get("features")
    if not isinstance(features, dict):
        features = {}
        body["features"] = features
    features["web_search"] = False


def trace(rid: str, path: str, images: list, started: float) -> None:
    shapes = ",".join(shape_of(item) for item in images) or "-"
    size = sum(len(item) for item in images)
    elapsed = int((time.monotonic() - started) * 1000)
    print(
        f"earendel-view id={rid} path={path} images={len(images)} "
        f"image_bytes={size} px={shapes} ms={elapsed}",
        flush=True,
    )


def shape_of(payload: str) -> str:
    try:
        raw = base64.b64decode(payload[:96] + "==", validate=False)
    except Exception:
        return "-"
    if len(raw) >= 24 and raw.startswith(b"\x89PNG\r\n\x1a\n"):
        width, height = struct.unpack(">II", raw[16:24])
        return f"{width}x{height}"
    return "-"


def last_user_index(messages: list) -> int | None:
    for index in range(len(messages) - 1, -1, -1):
        if isinstance(messages[index], dict) and messages[index].get("role") == "user":
            return index
    return None


def text_of(message: dict) -> str:
    content = message.get("content")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for item in content:
            if isinstance(item, dict) and item.get("type") == "text":
                parts.append(item.get("text") or "")
        return "\n".join(parts)
    return ""


def collect_images(message: dict) -> list[str]:
    found = []
    seen = set()

    def add(payload):
        if payload and payload not in seen:
            seen.add(payload)
            found.append(payload)

    content = message.get("content")
    if isinstance(content, list):
        for item in content:
            if not isinstance(item, dict) or item.get("type") not in ("image_url", "input_image"):
                continue
            image = item.get("image_url")
            url = image.get("url") if isinstance(image, dict) else image if isinstance(image, str) else ""
            add(payload_of(url or ""))
    for file in message.get("files") or []:
        if not isinstance(file, dict):
            continue
        if file.get("type") != "image" and not str(file.get("content_type") or "").startswith("image/"):
            continue
        add(payload_of(file.get("url") or ""))
    return found


def payload_of(url: str) -> str:
    if url.startswith("data:image/") and "," in url:
        return url.split(",", 1)[1]
    return ""


def reads_pictures(model: str) -> bool:
    """The engine lists `model` with `earendel_vision` (its projector on disk). One listed without it (an install
    from before 2026-12-11 whose projector has not arrived) is never asked: the engine's «not yet» would pass for
    the reading."""
    try:
        with urllib.request.urlopen(f"{OLLAMA_URL}/api/tags", timeout=3) as response:
            listed = json.loads(response.read().decode()).get("models") or []
    except Exception:
        return False
    return any(isinstance(m, dict) and m.get("name") == model and m.get("earendel_vision") is True for m in listed)


def describe(images: list[str], question: str, model: str) -> str:
    if not reads_pictures(model):
        raise VisionError("proiettore")
    prompt = say(DESCRIBE)
    if question:
        prompt = f"{prompt}\n{say(QUESTION)} {question}"
    body = {
        "model": model,
        "stream": False,
        # A description, not an answer: no reasoning first. No window or keep_alive of its own: the loaded
        # level serves it as it is and stays as long as it would.
        "think": False,
        "messages": [
            {
                "role": "user",
                "content": prompt,
                "images": images,
            }
        ],
    }
    request = urllib.request.Request(
        f"{OLLAMA_URL}/api/chat",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=120) as response:
            raw = response.read().decode()
    except TimeoutError as error:
        raise VisionError("tempo") from error
    except urllib.error.URLError as error:
        reason = getattr(error, "reason", None)
        if isinstance(reason, TimeoutError):
            raise VisionError("tempo") from error
        raise VisionError("ollama") from error
    except Exception as error:
        raise VisionError("ollama") from error
    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as error:
        raise VisionError("risposta") from error
    content = ((payload.get("message") or {}).get("content") or "").strip()
    if not content:
        raise VisionError("vuota")
    return content


def attach(message: dict, description: str) -> None:
    note = f"{say(MARKER)}\n{description}"
    question = text_of(message).strip()
    message["content"] = f"{question}\n\n{note}".strip() if question else note
    if "files" in message:
        message["files"] = [
            file
            for file in message.get("files") or []
            if not (
                isinstance(file, dict)
                and (
                    file.get("type") == "image"
                    or str(file.get("content_type") or "").startswith("image/")
                )
            )
        ]


def strip_images(message: dict) -> None:
    content = message.get("content")
    if isinstance(content, list):
        message["content"] = text_of(message)
    files = message.get("files")
    if isinstance(files, list):
        message["files"] = [
            file
            for file in files
            if not (
                isinstance(file, dict)
                and (
                    file.get("type") == "image"
                    or str(file.get("content_type") or "").startswith("image/")
                )
            )
        ]


def _check():
    sample = {
        "role": "user",
        "content": [
            {"type": "text", "text": "che testo c'è?"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}},
        ],
        "files": [{"type": "image", "url": "data:image/png;base64,QUJD"}],
    }
    assert collect_images(sample) == ["QUJD"]
    attach(sample, "EAR-4421")
    assert sample["content"].startswith("che testo c'è?")
    assert "EAR-4421" in sample["content"]
    assert sample["files"] == []

    calls = []

    def blocked(images, question, model):
        calls.append(model)
        return "un cartello"

    original, listed = describe, reads_pictures
    globals()["describe"] = blocked
    globals()["reads_pictures"] = lambda model: model == "qwen3.6:35b-coding"
    # A level that reads pictures gets the photo itself (2026-12-11); any other model's photo is read by Arc
    # Light. A picture is not a reason to search; a request to search still searches.
    try:
        for model in ("qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding", "cloud/anthropic/claude-sonnet-5-5"):
            _READINGS.clear()
            read = asyncio.run(Filter().inlet({"model": model, "features": {"web_search": True}, "messages": [
                {"role": "user", "content": [{"type": "text", "text": "che colore è?"},
                                             {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}]}))
            sees = model == "qwen3.6:35b-coding"
            assert (MARKER in text_of(read["messages"][0])) is not sees, model
            assert bool(collect_images(read["messages"][0])) is sees, model
            assert read["features"]["web_search"] is False, model
        assert calls == ["qwen3.5:9b", "qwen3.5:9b", "qwen3.5:9b"], calls
        _READINGS.clear()
        asked = asyncio.run(Filter().inlet({"model": "qwen3.5:9b", "features": {"web_search": True}, "messages": [
            {"role": "user", "content": [{"type": "text", "text": "cerca sul web chi ha dipinto questo"},
                                         {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}]}))
        assert asked["features"]["web_search"] is True
    finally:
        globals()["describe"], globals()["reads_pictures"] = original, listed
        _READINGS.clear()

    async def heartbeat():
        seen = []

        async def beat():
            started = time.monotonic()
            await asyncio.sleep(0.02)
            seen.append(time.monotonic() - started)

        def blocking():
            time.sleep(0.2)

        await asyncio.gather(beat(), asyncio.to_thread(blocking))
        assert seen[0] < 0.1

    asyncio.run(heartbeat())
    print("ok")


if __name__ == "__main__":
    _check()

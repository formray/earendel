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
VISION_MODEL = "qwen3-vl:8b"
# Chat models that accept an image themselves; the others get the dedicated
# vision model's description. Since 2026-11-29 none of Arc's levels loads an
# image projector (Light Gemma 4 E4B, Medium Qwen3.8 27B, Heavy Inkling 2 Mini
# and the alternatives are pinned without theirs, engine catalog.rs), so every level gets the
# description. Heavy, Qwen3.6 35B-A3B until then, saw images itself.
VISION_CHAT = set()
MARKER = "Foto allegata, letta sul Mac:"
FAILURES = {
    "tempo": "La foto non si è potuta leggere: tempo scaduto.",
    "ollama": "La foto non si è potuta leggere: il modello visivo non risponde.",
    "risposta": "La foto non si è potuta leggere: risposta non valida.",
    "vuota": "La foto non si è potuta leggere: il modello visivo non ha descritto nulla.",
}
MARKER_EN = "Photo attached, read on the Mac:"
DESCRIBE = "Descrivi con precisione ciò che si vede, incluso ogni testo. Solo i fatti visibili."
QUESTION = "Domanda a cui rispondere con quei fatti:"
# What this filter tells the model and the person in the English app (2026-11-29), keyed by its Italian.
ENGLISH = {
    MARKER: MARKER_EN,
    FAILURES["tempo"]: "The photo could not be read: time ran out.",
    FAILURES["ollama"]: "The photo could not be read: the vision model does not answer.",
    FAILURES["risposta"]: "The photo could not be read: invalid answer.",
    FAILURES["vuota"]: "The photo could not be read: the vision model described nothing.",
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
        continuation = bool(meta.get("assistant_message_id") or body.get("assistant_message_id"))
        if model in VISION_CHAT:
            if images and not read_already(message):
                quiet_search(body, question)
                trace(rid, "gia" if continuation else "diretta", images, started)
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
            description, how = await asyncio.to_thread(reading, found, text_of(item).strip())
            attach(item, description)
            if earendel_tabular is not None and earendel_tabular.is_table_turn(chat_id):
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


def reading(images: list[str], question: str) -> tuple[str, str]:
    """The reading of `images` for `question` and how it was had: «fallback» read now, «memoria» reused,
    «errore» when the vision model failed (the failure's sentence is the reading, never kept)."""
    key = hashlib.sha256("\n".join([question, say(DESCRIBE), *images]).encode()).hexdigest()
    if key in _READINGS:
        return _READINGS[key], "memoria"
    try:
        description = describe(images, question)
    except VisionError as error:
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


def describe(images: list[str], question: str) -> str:
    prompt = say(DESCRIBE)
    if question:
        prompt = f"{prompt}\n{say(QUESTION)} {question}"
    body = {
        "model": VISION_MODEL,
        "stream": False,
        "keep_alive": "2m",
        # 256K, the minimum for every service (founder decision 2026-10-29), the vision model too.
        "options": {"num_ctx": 262144},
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

    calls = {"n": 0}

    def blocked(images, question):
        calls["n"] += 1
        return "non doveva"

    original = describe
    globals()["describe"] = blocked
    # A model that sees images itself gets them as they are. No shipped chat model does today
    # (VISION_CHAT is empty), so a stand-in tries the path.
    VISION_CHAT.add("sees-itself")
    try:
        direct = {
            "model": "sees-itself",
            "features": {"web_search": True},
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": "che colore è?"},
                        {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}},
                    ],
                }
            ],
        }
        seen = asyncio.run(Filter().inlet(direct))
        assert calls["n"] == 0
        assert isinstance(seen["messages"][0]["content"], list)
        assert seen["features"]["web_search"] is False

        asked = {
            "model": "sees-itself",
            "features": {"web_search": True},
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": "cerca sul web chi ha dipinto questo"},
                        {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}},
                    ],
                }
            ],
        }
        kept = asyncio.run(Filter().inlet(asked))
        assert kept["features"]["web_search"] is True
        assert calls["n"] == 0

        again = asyncio.run(
            Filter().inlet(
                {
                    "model": "sees-itself",
                    "messages": direct["messages"],
                },
                __metadata__={"assistant_message_id": "already"},
            )
        )
        assert calls["n"] == 0
        assert isinstance(again["messages"][0]["content"], list)

        # No chat model has a projector of its own (Light and Medium 2026-11-25, Heavy Inkling 2 Mini
        # 2026-11-29): the vision model reads the photo.
        for model in ("qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"):
            _READINGS.clear()
            read = asyncio.run(Filter().inlet({"model": model, "messages": [
                {"role": "user", "content": [{"type": "text", "text": "che colore è?"},
                                             {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}]}))
            assert MARKER in text_of(read["messages"][0]), model
            assert not collect_images(read["messages"][0]), model
        assert calls["n"] == 3
    finally:
        globals()["describe"] = original
        VISION_CHAT.discard("sees-itself")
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

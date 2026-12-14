"""
title: Probe filter __ID__
description: An oracle probe: records what Open WebUI hands a filter and marks the messages it passes on.
"""

# The 1.37.0 oracle's probe of a person's own filter. oracle.sh makes copies with __ID__ (its id),
# __PRIORITY__ (where it sorts beside Earendel's own filters, which sort at 0 by id) and __TOGGLE__.
# Each hook appends one JSON line to __LOG__: the body's keys and its messages (role, the first 300
# characters), never a token; inlet and outlet add a visible mark so the recording shows their place.
import json

from pydantic import BaseModel


def _record(event, body):
    messages = [{"role": m.get("role"), "content": str(m.get("content"))[:300]} for m in (body or {}).get("messages") or []]
    with open("__LOG__", "a", encoding="utf-8") as out:
        out.write(json.dumps({"probe": "__ID__", "event": event, "keys": sorted((body or {}).keys()), "messages": messages}, sort_keys=True) + "\n")


class Filter:
    class Valves(BaseModel):
        priority: int = __PRIORITY__

    def __init__(self):
        self.valves = self.Valves()
        self.toggle = __TOGGLE__

    async def inlet(self, body: dict, __user__: dict = None) -> dict:
        _record("inlet", body)
        for m in reversed(body.get("messages") or []):
            if m.get("role") == "user" and isinstance(m.get("content"), str):
                m["content"] += "\n[inlet __ID__]"
                break
        return body

    def stream(self, event: dict) -> dict:
        with open("__LOG__", "a", encoding="utf-8") as out:
            out.write(json.dumps({"probe": "__ID__", "event": "stream"}) + "\n")
        return event

    async def outlet(self, body: dict, __user__: dict = None) -> dict:
        _record("outlet", body)
        for m in reversed(body.get("messages") or []):
            if m.get("role") == "assistant" and isinstance(m.get("content"), str):
                m["content"] += " [outlet __ID__]"
                break
        return body

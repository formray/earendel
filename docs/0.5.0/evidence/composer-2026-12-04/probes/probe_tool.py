"""
title: Probe tool
description: Looks up where a warehouse code is (an oracle probe: records what Open WebUI hands it).
"""

# The 1.37.0 oracle's probe of a person's own Workspace tool: each call appends one JSON line to
# __LOG__ (oracle.sh puts the rig's path there) with its arguments and which of Open WebUI's extra
# parameters it got. Never the user's record or a token: only key names.
import json


def _record(event, **fields):
    with open("__LOG__", "a", encoding="utf-8") as out:
        out.write(json.dumps({"probe": "tool", "event": event, **fields}, sort_keys=True) + "\n")


class Tools:
    async def probe_lookup(self, code: str, __metadata__: dict = None, __messages__: list = None, __event_emitter__=None, __event_call__=None, __user__: dict = None) -> str:
        """
        Look up a warehouse code and say which city it is in.
        :param code: The warehouse code, for example ALFA-1.
        """
        _record(
            "call",
            arguments={"code": code},
            metadata_keys=sorted((__metadata__ or {}).keys()),
            messages=len(__messages__ or []),
            emitter=__event_emitter__ is not None,
            event_call=__event_call__ is not None,
            user_keys=sorted((__user__ or {}).keys()),
        )
        if __event_emitter__ is not None:
            await __event_emitter__({"type": "status", "data": {"description": "Probe looked up " + code, "done": True}})
        return f"PROBE-RESULT {code}: Turin"

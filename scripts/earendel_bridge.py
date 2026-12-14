"""
title: Earendel bridge
author: Earendel
version: 1
description: Lets Earendel's own chat run Open WebUI's code for a turn: document search and the built-in tools.
"""

# An action function that no model lists and that is not global, so it shows no button anywhere.
# Earendel's host calls it with POST /api/chat/actions/earendel_bridge as the signed-in admin, one
# operation per call (`op` in the body), and reads plain data back. Every operation runs Open
# WebUI's own functions, so its settings, its vector store and its embedder decide, as in a turn
# of today's chat. Open WebUI's modules are imported inside each operation: one that moved in a
# later Open WebUI breaks that operation, never the pin.

BRIDGE_VERSION = 2

# The built-in tools the new chat runs here: notes, automations and the calendar. The others are
# Arc's own (the time, web search, skills, the chats, ask_user as a card in the chat). Refused here
# too, whatever the caller asks.
CALLABLE = frozenset(
    {
        "search_notes",
        "view_note",
        "write_note",
        "replace_note_content",
        "create_automation",
        "update_automation",
        "list_automations",
        "toggle_automation",
        "delete_automation",
        "search_calendar_events",
        "create_calendar_event",
        "update_calendar_event",
        "delete_calendar_event",
    }
)

# Version 2: the knowledge tools of a Workspace model with knowledge attached (`meta.knowledge`), which
# Open WebUI keeps to that knowledge. Without attached knowledge the same names search all of the
# person's knowledge: those are not run here, that knowledge comes with «#».
ATTACHED_KNOWLEDGE = frozenset(
    {
        "list_knowledge",
        "search_knowledge_files",
        "grep_knowledge_files",
        "query_knowledge_files",
        "view_file",
        "view_knowledge_file",
    }
)


def _callable(name, model, body):
    if name in CALLABLE:
        return True
    if name not in ATTACHED_KNOWLEDGE:
        return False
    from open_webui.utils.tools import get_attached_knowledge

    return bool(get_attached_knowledge(model, _metadata(body)))


async def _quiet(*_args, **_kwargs):
    """The event emitter of a call nobody watches: the host shows the turn itself."""
    return None


async def _user(given):
    from open_webui.models.users import Users

    user = await Users.get_user_by_id((given or {}).get("id", ""))
    if user is None:
        raise ValueError("no such user")
    return user


def _metadata(body):
    return {
        # The model the person chose, as today's turn names it (an automation runs with it).
        "model_id": body.get("workspace_model") or body.get("model"),
        "chat_id": body.get("chat_id"),
        "message_id": body.get("id"),
        "session_id": body.get("session_id"),
        "files": body.get("files") or [],
    }


async def _retrieve(body, given, request):
    """Today's search of a turn's files and knowledge (`chat_completion_files_handler`): the
    person's Documents settings, query generation as configured, the same sources."""
    from open_webui.utils.middleware import chat_completion_files_handler

    form = {
        "model": body["model"],
        "messages": body.get("messages") or [],
        "metadata": {**_metadata(body), "files": body.get("items") or []},
    }
    _, flags = await chat_completion_files_handler(request, form, {"__event_emitter__": _quiet}, await _user(given))
    return {"ok": True, "sources": (flags or {}).get("sources") or []}


async def _model(body, model):
    """The turn's model with its row as Open WebUI's database holds it now: the list in Open WebUI's
    memory keeps a Workspace model as it was when the page last asked for it, and lacks one made
    since. So the route is called with its base (`model`), and `workspace_model` names the row."""
    from open_webui.models.models import Models

    model = dict(model or {})
    wanted = body.get("workspace_model") or model.get("id") or ""
    row = await Models.get_model_by_id(wanted)
    if row is not None:
        model["id"] = wanted
        model["info"] = row.model_dump()
    return model


async def _builtins(body, given, request, model):
    """`model`: the turn's, its row read (`_model`)."""
    from open_webui.utils.tools import get_builtin_tools

    chat_id = body.get("chat_id")
    extra = {
        "__user__": given or {},
        "__event_emitter__": _quiet,
        "__event_call__": None,
        "__metadata__": _metadata(body),
        "__chat_id__": chat_id,
        "__message_id__": body.get("id"),
        "__skill_ids__": body.get("skill_ids") or [],
    }
    return await get_builtin_tools(request, extra, body.get("features") or {}, model)


async def _builtin_tools(body, given, request, model):
    """The built-in tools today's turn offers this model, each with its spec, in today's order;
    `callable` says which of them this bridge runs."""
    model = await _model(body, model)
    tools = await _builtins(body, given, request, model)
    return {"ok": True, "tools": [{"name": name, "spec": tool["spec"], "callable": _callable(name, model, body)} for name, tool in tools.items()]}


async def _call_tool(body, given, request, model):
    """One call of a built-in tool, as today's turn makes it: unknown arguments dropped, an error
    becomes `{"error": …}`, the result turned into the text the model reads."""
    from open_webui.utils.middleware import process_tool_result
    from open_webui.utils.tools import get_updated_tool_function

    name = body.get("name") or ""
    model = await _model(body, model)
    if not _callable(name, model, body):
        return {"ok": False, "error": f"not callable through the bridge: {name}"}
    tools = await _builtins(body, given, request, model)
    tool = tools.get(name)
    if not tool:
        return {"ok": True, "content": f'Error: Tool "{name}" not found.'}
    params = body.get("arguments") or {}
    if not isinstance(params, dict):
        return {"ok": True, "content": f"Error: Tool call arguments for `{name}` must be a JSON object. Please try again."}
    allowed = tool.get("spec", {}).get("parameters", {}).get("properties", {}).keys()
    params = {key: value for key, value in params.items() if key in allowed}
    try:
        function = await get_updated_tool_function(
            function=tool["callable"],
            extra_params={"__messages__": body.get("messages") or [], "__files__": body.get("files") or []},
        )
        result = await function(**params)
    except Exception as e:  # as today's turn: the model reads the error
        result = {"error": str(e)}
    content, _files, _embeds = await process_tool_result(request, name, result, "builtin", False, _metadata(body), await _user(given))
    return {"ok": True, "content": content}


class Action:
    async def action(self, body: dict, __user__=None, __request__=None, __model__=None):
        # Every answer names this bridge's version: a host that speaks another one has setup pin it again.
        return {**await self._run(body, __user__, __request__, __model__), "version": BRIDGE_VERSION}

    async def _run(self, body, __user__, __request__, __model__):
        op = body.get("op")
        try:
            if op == "version":
                return {"ok": True}
            if op == "retrieve":
                return await _retrieve(body, __user__, __request__)
            if op == "builtin_tools":
                return await _builtin_tools(body, __user__, __request__, __model__)
            if op == "call_tool":
                return await _call_tool(body, __user__, __request__, __model__)
            return {"ok": False, "error": f"unknown op: {op}"}
        except Exception as e:  # data, not a 400: the host tells a broken bridge from a missing one
            return {"ok": False, "error": f"{type(e).__name__}: {e}"}

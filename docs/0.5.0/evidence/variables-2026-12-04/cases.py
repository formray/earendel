"""Expected renderings of `{{chat.variables.…}}` and `{{user.variables.…}}` from today's shipped
Open WebUI (`open_webui/utils/chat_variables.py`), for host/crates/chat/tests/variables.rs.
Run: python3 -I cases.py <path to chat_variables.py> > host/crates/chat/tests/fixtures/variables_cases.json
The module is loaded with a stand-in for `open_webui.utils.json_codec` (stdlib json, which the
codec's own docstring says it matches for `dumps`/`loads` with default arguments)."""
import json, sys, types

codec = types.ModuleType("open_webui.utils.json_codec")
class JSONCodec:
    JSONDecodeError = json.JSONDecodeError
    loads = staticmethod(json.loads)
    dumps = staticmethod(json.dumps)
codec.JSONCodec = JSONCodec
for name in ("open_webui", "open_webui.utils"):
    sys.modules[name] = types.ModuleType(name)
sys.modules["open_webui.utils.json_codec"] = codec
source = open(sys.argv[1]).read().split("async def resolve_system_prompt")[0]
cv = types.ModuleType("chat_variables")
exec(compile(source, "chat_variables.py", "exec"), cv.__dict__)

SEL = '{{chat.variables.tono|select:options=["breve","lungo"]:default="breve"}}'
cases = [
    ("select default", "Tono " + SEL + ".", {}, {}),
    ("select value", "Tono " + SEL + ".", {"tono": "lungo"}, {}),
    ("select value outside options empties all", "Tono " + SEL + " {{chat.variables.altro}}.", {"tono": "medio", "altro": "x"}, {}),
    ("number twice", "{{chat.variables.n|number:min=1:max=5}} e {{ chat.variables.n }}", {"n": 3}, {}),
    ("conflicting definitions", '{{chat.variables.a|text:default="x"}} {{chat.variables.a|text:default="y"}} {{chat.variables.b}}', {"b": "v"}, {}),
    ("same definition twice", '{{chat.variables.a|text:default="x"}} {{chat.variables.a|text:default="x"}}', {}, {}),
    ("bad key", '{{chat.variables.Bad}} {{chat.variables.ok|text:default="k"}}', {"ok": "s"}, {}),
    ("select without options", "{{chat.variables.s|select}} {{chat.variables.t}}", {"t": "v"}, {}),
    ("crlf", "{{chat.variables.x}}", {"x": "ciao\r\nmondo"}, {}),
    ("flag default", "{{chat.variables.f|checkbox:default}}", {}, {}),
    ("list default", "{{chat.variables.t|number:default=[0.5, 2]}}", {}, {}),
    ("float and bool values", "{{chat.variables.a}}|{{chat.variables.b}}|{{chat.variables.c}}|{{chat.variables.d}}", {"a": 1.0, "b": True, "c": 1e-05, "d": None}, {}),
    ("value too long", "{{chat.variables.x}} {{chat.variables.y}}", {"x": "a" * 20001, "y": "b"}, {}),
    ("empty value takes default", '{{chat.variables.x|text:default="d"}}', {"x": ""}, {}),
    ("spaces", '{{  chat.variables.k  |  text : default = "d e"  }}', {}, {}),
    ("quoted colon", '{{chat.variables.k|text:placeholder="a:b":default="c=d"}}', {}, {}),
    ("type property overrides", '{{chat.variables.k|text:type=select:options=["z"]}}', {"k": "z"}, {}),
    ("required false string is truthy", '{{chat.variables.k|text:required="false"}}', {}, {}),
    ("select number options", "{{chat.variables.n|select:options=[1,2]}}", {"n": 1.0}, {}),
    ("unclosed and triple braces", "{{{chat.variables.x}}} {{chat.variables.x} {{chat.variables.x |}}", {"x": "v"}, {}),
    ("user variables", "{{user.variables.sede}}/{{user.variables.Bad}}/{{ user.variables.manca | default }}/{{user.variables.n}}", {}, {"sede": "Roma", "Bad": "no", "n": "1"}),
    ("chat then user", "{{chat.variables.c}} {{user.variables.u}}", {"c": "{{user.variables.u}}"}, {"u": "U"}),
]
out = []
for name, template, chat, user in cases:
    rendered = cv.render_chat_variables(template, chat, required=False)
    rendered = cv.render_user_variables(rendered, user)
    schema = cv.get_chat_variables_schema(template)
    out.append({"name": name, "template": template, "chat": chat, "user": user, "rendered": rendered,
                "fields": (schema or {}).get("fields", [])})
json.dump(out, sys.stdout, ensure_ascii=False, indent=1)

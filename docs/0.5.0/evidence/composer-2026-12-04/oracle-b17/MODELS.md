# Workspace custom model cases (recorded 2026-12-04)

The rig's Workspace model `reviewer` (made with `POST /api/v1/models/create`): base `qwen3.5:9b`,
`params` `{"system": "You review code for {{USER_NAME}}. Today is {{CURRENT_WEEKDAY}}.",
"temperature": 0.3, "top_k": 20}`, `meta.skillIds` `["brevity"]`, no `builtinTools`, no `toolIds`.
Each request is sent as the page sends it (`model_item` from `GET /api/models`); the question is
«Review this: x = 1».

| Case | Model | Chat Controls | Request | Engine |
|---|---|---|---|---|
| base | `qwen3.5:9b` (Arc's pinned row) | none | `request-11.json` | `engine-11.jsonl` |
| A | `reviewer` | none | `request-12.json` | `engine-12.jsonl` |
| B | `reviewer` | system «Chat prompt for {{USER_NAME}}.», temperature 0.9 | `request-13.json` | `engine-13.jsonl` |

Measured, base to A:

- `model` is the base, `qwen3.5:9b`.
- The model's prompt, rendered («You review code for Ada. Today is Friday.»), comes first in the
  system message, then `\n`, then the whole system message of the base case unchanged (Arc's head,
  date line, skills): Open WebUI's Ollama route prepends it after every filter ran
  (`routers/ollama.py` 1144-1149, `add_or_update_system_message`).
- `options`: the model's `temperature` and `top_k` are added (`apply_model_params_to_body`: only a key
  the request does not have). `num_ctx` is 262144, not the base's 32768: Earendel's filter keys its
  context table on the request's model id (`scripts/context_budget.py` `MODEL_NUM_CTX.get(model,
  262144)`), and `reviewer` is not in it.
- `keep_alive` (-1 on the base) is gone: it is a parameter of Arc's pinned row, which a Workspace
  model does not inherit.
- `tools`: the base gets `get_current_timestamp`, `calculate_timestamp`, `view_skill`; A gets those
  plus Open WebUI's whole built-in set (`ask_user`, knowledge bases, chats, notes, automations,
  calendar: 26 in all). Arc's pinned rows turn those off with `meta.builtinTools`; a Workspace model
  has no such entry, so every built-in is on.
- `meta.skillIds` changes nothing: the skills block is the same manifest as the base's (every active
  skill is listed or mentioned anyway, as for the menu's `skill_ids`).
- `think` is false in both.

A to B: the chat's prompt stays where the Controls prompt goes for the base (after Arc's head,
before the skills, with a blank line), the model's prompt still first; the chat's temperature (0.9)
wins over the model's, the model's `top_k` stays.

Read in b17's code, not recorded as a case:

- Choosing a model on the page (`Chat.svelte`, model change): tools are `meta.toolIds` (even an empty
  list) kept to those in the Tools list, each once, else the person's own default tools; skills are
  those of `meta.skillIds` that are on, else none; filters are `meta.defaultFilterIds` among the
  model's `filters`, else unchanged; web search follows `meta.defaultFeatureIds` only when the model's
  `capabilities.web_search` allows it and features are named. Hidden (`meta.hidden`) only takes a
  model off the selector.
- `meta.knowledge` (`middleware.py` 2604-2640, 3104-3120): with native function calling it is listed
  to the model as `<knowledge>` tags for Open WebUI's knowledge tools; with legacy calling it is added
  to the request's files. The new chat does not use it yet; it belongs to «#».

What `num_ctx` 262144 does on a 32K base today (read 2026-12-04, no model run):

- The engine never reads a request's `num_ctx`: b17's `earendel-engine` binary holds no `num_ctx`
  string at all, and its source (`host/crates/engine/src/translate.rs` 9-10) says the loaded model's
  preset fixes the context. So no reload at 256K and no memory cost: not a memory bug.
- What it changes is Earendel's own filter: `context_budget.py` budgets the prompt at 262144
  (`MODEL_NUM_CTX.get(model, 262144)`, the Workspace id is not in it) instead of 32768, so it neither
  folds repetitions nor refuses a chat that does not fit. The engine then refuses it itself before
  generating (`facade.rs` `prompt_room`, 413 «This request exceeds the context available for an
  answer…», present in b17's binary): a refusal, not a silent cut, but not the base's words.
- The new chat counts a Workspace model at its base's context, so such a chat gets the base's own
  refusal (`TOO_LONG`) before the engine is asked: `chat_models_turn.rs`, a 42,000-character
  question on `qwen3.5:9b` and on `reviewer`, the same refusal and no engine call.

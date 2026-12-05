# Test fixtures

`chatgpt-test-rsa.pk8`: a 2048-bit RSA private key (PKCS#8, DER) made for the tests on 2026-11-01
with `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -outform DER`. It signs the fake
OpenAI ID tokens in `tests/cloud.rs` and is trusted by nothing else. Not a secret.

`cloud-tools/` (2026-11-02, design docs/design/cloud-tools.md): `openwebui-turn-1.json` and
`openwebui-turn-2.json` are Ollama `/api/chat` bodies in the shape Open WebUI 0.11.4 sends with native
function calling (`utils/payload.py` `convert_messages_openai_to_ollama`: tool calls with `id` and
object arguments, tool results with `tool_call_id`); `search_web` and `fetch_url` carry the
descriptions Open WebUI derives from its built-in tools' docstrings (`tools/builtin.py`).
`MODEL` and `CALL_ID` are filled in by the test. `anthropic-search.sse`, `openai-search.sse` and
`chatgpt-search.sse` are provider streams calling `search_web`, written from each provider's
documented event format (Anthropic Messages streaming; OpenAI Chat Completions chunks, which xAI
also sends; the Responses API's `response.output_item.done`), not captured from a live call: no
provider was called. A live capture replaces them once the coordinator's live check has run.

`cloud-usage/` (2026-11-02): `xai-docs.sse` is xAI's streamed Chat Completions as docs.x.ai's
streaming guide shows it (a cumulative `usage` object in every chunk, `prompt_tokens_details`,
`system_fingerprint`); `xai-no-usage.sse` is the same stream with no `usage` at all, as the live
final27o egress records imply (grok-4.7 calls with bytes in and out but 0 tokens);
`openai-no-usage-chunk.sse` is OpenAI's stream without the final usage chunk (an interrupted or
non-reporting stream). Written from the documented formats, not captured.

`qwen36-mtp-manifest.json` is the original registry manifest for
`library/qwen3.6:35b-a3b-mtp-q8_0` preserved by the Earendel model staging run.
Its exact bytes pin the model and image-projector layers for the Qwen MTP offer.

`llama-sse/` (2026-12-04, session 4 of 0.5.0, the direct `/v1/chat/completions` path): llama-server's
streamed chat chunks as b12649 writes them (`tools/server/server-task.cpp`
`to_json_oaicompat_chat_stream`, `server-chat.cpp` `server_chat_msg_diff_to_json_oaicompat`,
`server-common.cpp` `server_slot_stats::to_json`): the opening `{"role":"assistant","content":null}`,
reasoning and content deltas, a tool call whose name and argument pieces arrive as separate deltas, the
finish chunk, then the `include_usage` chunk with empty `choices`, `usage` and `timings`. `ROUTER` is
replaced by the router id in the tests. `tool-turn.sse` reads 300 new prompt tokens over 6,700 cached
(`usage.prompt_tokens` 7,000 holds both); `text-cut.sse` ends at its bound (`length`). Written from
the source, not captured from a live model: the first engine window of the direct path captures real
ones from Inkling 2 Mini Q8_0 and replaces them.
`captured-tool-turn.sse` and `captured-text-cut.sse` (2026-12-04 09:13 UTC) are captured: llama-server b12649
(`system_fingerprint` b12649-1f8baae28) serving Inkling 2 Mini Q8_0 at 256K, asked directly on its router port
with `stream_options.include_usage`, temperature 0; the tool turn at `reasoning_effort` low with one
`write_file` tool, the cut answer at `none` with `max_tokens` 12. Only the model id is replaced by `ROUTER`.
What they show that the written ones did not: the first tool-call delta carries `arguments: "{"` with the
name; Inkling writes `content` before `path`, so a call's path is known only at its end; at `none` Inkling
still reasons (the 12 cut tokens are all reasoning, no content). The written fixtures stay: they pin a
cached prompt and a path written first.

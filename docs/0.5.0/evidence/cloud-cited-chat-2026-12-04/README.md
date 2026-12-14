# A cloud turn whose question cites a chat, live (2026-12-04)

Debug host from `builds/latest` (947d2ef3f) on 47453, isolated home and support folder, scripted engine
on 47454 that lists one cloud model and keeps every `/api/chat` request whole (`engine.py`). No provider,
no model. `run.sh` starts both, `drive.py` runs the cases over HTTP, `live.txt` is the output.

1. A local chat says «the launch code is PELICAN-4».
2. A chat on `cloud/anthropic/claude-sonnet-5-5` asks about it with `references: [{conversation_id}]`.
   The request reached the cloud model through the engine with its pass header. The cited chat is
   `<source id="1" name="title" resource-type="chat" resource-id="id">` of the RAG template, at the end
   of the system message, with its text. The question opens with b17's `<attached_files>` list, then
   the person's words. The answer's `sources` part names the chat as `[1]`. No consent card appeared:
   it is a chat turn, not a project (cloud-models.md §5 rule 3).
3. A later cloud turn of the branch reads the chat again.

Result: all checks passed. Not covered: a real provider, and a cloud turn with an attached file.

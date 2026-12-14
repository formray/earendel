# 1.41.0 live: «Save Chat» on the debug host

`run.sh` on the host at `623238407`, isolated home and support folder, the loopback fake engine of
1.39.0's evidence (no model). Output: `live.txt`.

- A temporary chat with an uploaded file (`X-Conversation-Id`) and two turns. Before saving, the one
  file holding its words is the upload's bytes in `<support>/chat-temporary/` (§4.7: emptied at start).
- Save: `201`, a new id, not temporary, the title of its first question, the same message ids, listed;
  the temporary id `404`; the file now belongs to the saved chat and its content is served; saving a
  saved chat `400`; a new turn on the saved chat completes.
- After a restart: the saved chat `200` with its 6 messages, the file's content, 4 search hits.

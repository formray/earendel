# One projects list with the chat's projects, live (2026-12-04, 1.18.0)

Isolated debug host on 47411 with a scripted engine on 47412 (no model), app in English. One chat
message asked for a page; the job built `projects/chat/hello-f7f919`. Then `live.sh` called the host's
`/earendel/projects` routes with the chat's bearer and an `X-Earendel-Window` id, as the 0.6.0 pages
do. `live.txt`: status, route, body and answer of each call.

- `GET /earendel/projects` and `/choices` list `chat/hello-f7f919` (with its conversation).
- `recipe`, `data/inspect`, `review`, `preview` (a local URL) and `preview/stop` answer 200 for it.
- `review` answers with no job (`job_id: null`): the chat's jobs keep no review journal yet (G2).
- A made-up `chat/…` id is `project_not_found` and an id with `..` is `invalid_project`, with the
  routes' usual status (400), as for the account's own ids.

# 1.40.0 import: no change on the copy of the real webui.db

The copy of the real Open WebUI database (2026-12-03, read-only copy in the session scratchpad) was
imported twice into two isolated support folders: by the host at `65698750f` (1.39.0) and at
`ecc2e7790` (1.40.0), each with
`HOME=<iso>/home EARENDEL_TEST_ISOLATION=1 EARENDEL_SUPPORT_DIR=<iso>/support earendel-host chat import-open-webui --from <copy>`.
The copy cites only files (11 items, all on answers), so 1.40.0 must import it exactly as before.

Result: the two reports are byte for byte the same (`report.json`); `compare.py` read both
`chat.db` files read-only and found the 54 messages (per Open WebUI chat id: role, status, parts and
attachments without the random ids, extra) and the 11 attachments (name, media type, size, sha256,
source, url) equal:

    messages equal: True 54 files equal: True 11

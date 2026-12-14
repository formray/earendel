"""Compare two imports' chat.db, read-only: python3 -I compare.py <old/chat.db> <new/chat.db>."""
import json
import sqlite3
import sys


def dump(db):
    c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    convs = dict(c.execute("select id, imported_id from conversations"))

    def clean(parts):
        parts = json.loads(parts)
        for p in parts:
            p.pop("attachment_id", None)
        return json.dumps(parts)

    msgs = sorted(
        (convs[cid], role, status, clean(parts), json.dumps([{k: v for k, v in a.items() if k != "attachment_id"} for a in json.loads(att)]), extra or "")
        for cid, role, status, parts, att, extra in c.execute("select conversation_id, role, status, parts, attachments, extra from messages")
    )
    files = sorted(c.execute("select name, media_type, size, sha256, source, url from attachments"))
    return msgs, files


old, new = dump(sys.argv[1]), dump(sys.argv[2])
print("messages equal:", old[0] == new[0], len(old[0]), "files equal:", old[1] == new[1], len(old[1]))

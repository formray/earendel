"""Measure the chat event log without exporting prompts, code, identifiers or reasoning."""
import json
from pathlib import Path
import sqlite3
import unittest


QUERY = Path(__file__).resolve().parents[1] / "scripts" / "chat-turn-timing.sql"


class ChatTurnTiming(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.row_factory = sqlite3.Row
        self.db.execute("CREATE TABLE events(stream, seq, type, conversation_id, at, frame)")
        self.seq = 0

    def event(self, at, kind, message="secret", chat="A", part=None, *, stream=None):
        data = {"message_id": message, "text": "PRIVATE"}
        if part:
            data["part"] = {"type": part, "name": "PRIVATE", "text": "PRIVATE"}
        self.seq += 1
        self.db.execute("INSERT INTO events VALUES(?,?,?,?,?,?)",
                        (stream or chat, self.seq, kind, chat, at, json.dumps({"data": data})))

    def rows(self):
        self.db.execute("PRAGMA query_only = 1")
        result = [dict(row) for row in self.db.execute(QUERY.read_text())]
        self.assertNotIn("PRIVATE", json.dumps(result))
        self.assertNotIn("secret", json.dumps(result))
        return result

    def test_interleaving_and_multiple_files(self):
        self.event(1000, "turn.started")
        self.event(1010, "thinking.delta")
        self.event(1014, "turn.started", "other", "B")
        self.event(1020, "text.delta", "other", "B")
        self.event(1030, "part.added", part="file", stream="app")
        self.event(1040, "turn.finished", "other", "B")
        self.event(1900, "part.updated", part="thinking")
        self.event(1910, "part.added", part="tool_call")
        self.event(1912, "part.added", part="file")
        self.event(1940, "thinking.delta")
        self.event(2410, "part.added", part="tool_call")
        self.event(2420, "part.added", part="file")
        self.event(2480, "text.delta")
        self.event(2500, "turn.finished")
        first, other = self.rows()
        self.assertEqual(list(first.values()), [1, 1500, 10, 1480, 2, 0, 900, 2, 912, 1420, 588, 80])
        self.assertEqual(list(other.values()), [2, 26, None, 6, 0, 0, None, 0, None, None, None, None])

    def test_partial_turn_missing_start_and_separate_attempts(self):
        self.event(10, "part.added", part="file")
        self.event(20, "turn.finished")
        self.event(30, "turn.started")
        self.event(34, "part.added", part="job")
        self.event(57, "turn.finished")
        self.event(80, "turn.started")
        self.event(84, "part.added", part="tool_call")
        row, live = self.rows()
        self.assertEqual(row["jobs"], 1)
        self.assertEqual(row["elapsed_ms"], 27)
        self.assertIsNone(live["elapsed_ms"])
        self.assertEqual(live["files"], 0)
        self.assertEqual(live["longest_pre_tool_gap_ms"], 4)

    def test_empty(self):
        self.assertEqual(self.rows(), [])

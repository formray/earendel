-- sqlite3 -readonly -csv -header /path/to/isolated/chat.db < scripts/chat-turn-timing.sql
-- Offsets from turn.started in retained conversation streams. No message content, paths or
-- identifiers leave SQLite. Rows without turn.started cannot be timed. Missing finish is NULL.
-- A gap before a tool measures time since the preceding delta or structural milestone below.
-- It is neither evidence of a stall nor a measure of tool execution time. The interval after
-- the first file can include more tools or revisions. Always check the last file as well.
WITH selected AS (
    SELECT stream, seq, at, type, json_extract(frame, '$.data.message_id') AS msg,
           CASE WHEN type = 'part.added' THEN json_extract(frame, '$.data.part.type') END AS part
    FROM events
    WHERE stream = conversation_id
      AND type IN ('turn.started', 'thinking.delta', 'text.delta', 'part.added', 'turn.finished')
), milestones AS (
    SELECT *, sum(type = 'turn.started') OVER history AS attempt,
           lag(at) OVER history AS preceding
    FROM selected
    WHERE msg IS NOT NULL AND (type <> 'part.added' OR part IN ('file', 'tool_call', 'job'))
    WINDOW history AS (PARTITION BY stream, msg ORDER BY seq)
), turns AS (
    SELECT stream, msg, attempt,
           min(CASE WHEN type = 'turn.started' THEN at END) AS started,
           min(CASE WHEN type = 'turn.finished' THEN at END) AS finished,
           min(CASE WHEN type = 'thinking.delta' THEN at END) AS thought,
           min(CASE WHEN type = 'text.delta' THEN at END) AS text_at,
           count(CASE WHEN part = 'tool_call' THEN 1 END) AS tools,
           count(CASE WHEN part = 'job' THEN 1 END) AS jobs,
           max(CASE WHEN part = 'tool_call' THEN at - preceding END) AS gap,
           count(CASE WHEN part = 'file' THEN 1 END) AS files,
           min(CASE WHEN part = 'file' THEN at END) AS first_file,
           max(CASE WHEN part = 'file' THEN at END) AS last_file
    FROM milestones WHERE attempt > 0
    GROUP BY stream, msg, attempt
)
SELECT row_number() OVER (ORDER BY started, stream, msg, attempt) AS turn,
       finished - started AS elapsed_ms, thought - started AS first_thinking_ms,
       text_at - started AS first_text_ms, tools, jobs, gap AS longest_pre_tool_gap_ms,
       files, first_file - started AS first_file_ms, last_file - started AS last_file_ms,
       finished - first_file AS after_first_file_ms, finished - last_file AS after_last_file_ms
FROM turns ORDER BY turn;

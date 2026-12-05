#!/usr/bin/env python3
"""A byte relay in front of llama-server's router that records what each request asked for.

    python3 -B docs/0.5.0/s3-ab/effort_tap.py LISTEN_PORT TARGET_PORT LOG.jsonl

Bytes go through unchanged in both directions. For each HTTP request from the engine it logs the
method, path, model, `chat_template_kwargs`, top-level `reasoning_effort` and `thinking_budget_tokens`
(never the messages). Used once (0.5.0 s3, 2026-12-05) to show that a job at level «low» reaches
llama-server as `reasoning_effort: "low"`; `llama_tap.sh` puts it in front of the router.
"""
import asyncio
import json
import re
import sys
import time

LISTEN, TARGET, LOG = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
FIELDS = ('model', 'chat_template_kwargs', 'reasoning_effort', 'thinking_budget_tokens', 'stream')


def record(head, body):
    line = head.split(b'\r\n', 1)[0].decode('latin-1')
    entry = {'t': round(time.time(), 1), 'request': line}
    try:
        data = json.loads(body) if body else {}
        if isinstance(data, dict):
            entry.update({k: data[k] for k in FIELDS if k in data})
    except ValueError:
        found = re.search(rb'"reasoning_effort"\s*:\s*"([^"]*)"', body)
        entry['reasoning_effort_seen'] = found.group(1).decode() if found else None
    if not line.startswith('GET /health'):
        with open(LOG, 'a') as f:
            f.write(json.dumps(entry) + '\n')


async def pump(reader, writer, sniff=False):
    buf = b''
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
            if not sniff:
                continue
            buf += data
            while True:
                end = buf.find(b'\r\n\r\n')
                if end < 0:
                    break
                head = buf[:end]
                size = re.search(rb'(?im)^content-length:\s*(\d+)', head)
                need = end + 4 + (int(size.group(1)) if size else 0)
                if len(buf) < need:
                    break
                record(head, buf[end + 4:need])
                buf = buf[need:]
    except (ConnectionError, asyncio.CancelledError):
        pass
    finally:
        writer.close()


async def handle(client_reader, client_writer):
    try:
        server_reader, server_writer = await asyncio.open_connection('127.0.0.1', TARGET)
    except OSError:
        client_writer.close()
        return
    await asyncio.gather(pump(client_reader, server_writer, sniff=True), pump(server_reader, client_writer))


async def main():
    for _ in range(100):   # the engine may still hold its port reservation for a moment
        try:
            server = await asyncio.start_server(handle, '127.0.0.1', LISTEN)
            break
        except OSError:
            await asyncio.sleep(0.1)
    else:
        raise SystemExit(f'cannot listen on {LISTEN}')
    async with server:
        await server.serve_forever()


asyncio.run(main())

"""A measuring relay between a bench job and the engine (0.5.0 quick bench).

The developer job talks to the engine over plain HTTP/1.1 with `Connection: close` (job crate
`ollama.rs`). This relay accepts those connections on a loopback port, forwards every byte unchanged
in both directions, and records one JSON line per connection: when it opened, when the first byte of
the answer arrived, when the first thought, word and tool call came, when it closed, what the request
asked for (model, tools offered, structured format, thinking) and what the engine reported in its last
frame (prompt tokens evaluated and reused from the cache, their seconds, output tokens and seconds).

It changes nothing the job sees: bytes are relayed as they come, the parse runs on a copy after the
connection closes. Point the job at it with OLLAMA_URL and EARENDEL_ENGINE_PORT (the two ways the job
finds the engine), and every model call of the job goes through it: brief, actor turns, helpers,
acceptance and review alike.

    python3 bench/quick/proxy.py --upstream "$(python3 -B scripts/engine_address.py)" --log calls.jsonl
"""
import argparse
import hashlib
import json
import socket
import sys
import threading
import time
from urllib.parse import urlparse

CHUNK = 64 * 1024


# Parsing (pure) ----------------------------------------------------------------------------

def split_head(raw):
    """(start line, headers dict lower-cased, body bytes, head length) of an HTTP message."""
    end = raw.find(b'\r\n\r\n')
    if end < 0:
        return '', {}, b'', len(raw)
    lines = raw[:end].decode('latin-1').split('\r\n')
    headers = {}
    for line in lines[1:]:
        name, _, value = line.partition(':')
        headers[name.strip().lower()] = value.strip()
    return lines[0], headers, raw[end + 4:], end + 4


def dechunk(body):
    """[(payload bytes, offset in `body` where that payload ends)] of a chunked body; a torn last
    chunk keeps what arrived."""
    out, pos = [], 0
    while pos < len(body):
        line_end = body.find(b'\r\n', pos)
        if line_end < 0:
            break
        try:
            size = int(body[pos:line_end].split(b';')[0], 16)
        except ValueError:
            break
        if size == 0:
            break
        start = line_end + 2
        end = min(start + size, len(body))
        out.append((body[start:end], end))
        pos = start + size + 2
    return out


def body_segments(headers, body):
    """[(payload bytes, offset in body where it ends)] whatever the transfer encoding."""
    if headers.get('transfer-encoding', '').lower() == 'chunked':
        return dechunk(body)
    return [(body, len(body))]


def frames_with_offsets(segments):
    """Each newline-delimited JSON frame of the payload with the body offset where it ended."""
    frames, pending = [], b''
    for payload, ends_at in segments:
        pending += payload
        while b'\n' in pending:
            line, _, pending = pending.partition(b'\n')
            if line.strip():
                frames.append((line, ends_at))
    if pending.strip():
        frames.append((pending, segments[-1][1] if segments else 0))
    return frames


def time_at(arrivals, offset):
    """When the byte at `offset` of the response had arrived: arrivals are (end offset, time)."""
    for end, at in arrivals:
        if end >= offset:
            return at
    return arrivals[-1][1] if arrivals else None


def describe_request(raw):
    """What a request asked the engine for (never the messages themselves)."""
    start, headers, body, _ = split_head(raw)
    method, _, rest = start.partition(' ')
    path = rest.split(' ')[0]
    out = {'method': method, 'path': path, 'request_bytes': len(body)}
    try:
        payload = json.loads(body) if body.strip() else {}
    except ValueError:
        return out
    if not isinstance(payload, dict):
        return out
    messages = payload.get('messages') if isinstance(payload.get('messages'), list) else []
    first = messages[0].get('content', '') if messages and isinstance(messages[0], dict) else ''
    fmt = payload.get('format')
    options = payload.get('options') if isinstance(payload.get('options'), dict) else {}
    out.update({
        'model': payload.get('model'),
        'stream': payload.get('stream', True),
        'messages': len(messages),
        'tools': [t.get('function', {}).get('name') for t in payload.get('tools') or [] if isinstance(t, dict)],
        'format_keys': sorted((fmt.get('properties') or {}).keys())[:12] if isinstance(fmt, dict) else (fmt if isinstance(fmt, str) else None),
        'think': payload.get('think'),
        'reasoning_effort': payload.get('reasoning_effort'),
        'num_ctx': options.get('num_ctx', payload.get('num_ctx')),
        'num_predict': options.get('num_predict', payload.get('max_tokens')),
        'system_sha': hashlib.sha256(str(first)[:4000].encode('utf-8', 'replace')).hexdigest()[:12] if first else None,
    })
    return out


def ollama_like(chunk, final):
    """One SSE chunk of the direct wire as the fields an Ollama frame carries. llama-server's usage chunk
    (`timings`: `prompt_n` new, `cache_n` cached) is kept in `final` until the facade's closing chunk
    (`earendel`: done_reason, total_duration, reasoning) ends the answer."""
    if 'error' in chunk:
        return {'error': chunk['error']}
    if isinstance(chunk.get('timings'), dict):
        t = chunk['timings']
        ns = lambda ms: int(ms * 1e6) if isinstance(ms, (int, float)) else None
        final.update({'prompt_eval_count': t.get('prompt_n'), 'prompt_cached_count': t.get('cache_n'),
                      'prompt_eval_duration': ns(t.get('prompt_ms')), 'eval_count': t.get('predicted_n'),
                      'eval_duration': ns(t.get('predicted_ms'))})
    if isinstance(chunk.get('earendel'), dict):
        e = chunk['earendel']
        return {**final, 'done': True, 'done_reason': e.get('done_reason'), 'total_duration': e.get('total_duration'),
                'earendel_reasoning': e.get('reasoning')}
    choices = chunk.get('choices') if isinstance(chunk.get('choices'), list) else []
    delta = choices[0].get('delta') if choices and isinstance(choices[0], dict) and isinstance(choices[0].get('delta'), dict) else {}
    calls = [{'function': {'name': (c.get('function') or {}).get('name'),
                           'arguments': (c.get('function') or {}).get('arguments') or ''}}
             for c in delta.get('tool_calls') or [] if isinstance(c, dict)]
    return {'sse_piece': True,
            'message': {'thinking': delta.get('reasoning_content') or '', 'content': delta.get('content') or '',
                        'tool_calls': calls}}


def describe_response(raw, arrivals):
    """Status, the first thought / word / tool call times and the engine's own counts from the frames."""
    start, headers, body, head_len = split_head(raw)
    parts = start.split(' ')
    out = {'status': int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else None, 'response_bytes': len(body)}
    body_arrivals = [(end - head_len, at) for end, at in arrivals if end > head_len]
    thinking = content = calls = 0
    tool_names, last = [], None
    sse_final = {}
    first = {'t_first_thinking': None, 't_first_content': None, 't_first_tool_call': None}
    for line, ends_at in frames_with_offsets(body_segments(headers, body)):
        # The direct wire (S4, `/v1/chat/completions` from a job): SSE `data:` lines; `:` lines are heartbeats.
        sse = line.startswith(b'data:')
        if line.startswith(b':'):
            continue
        if sse:
            line = line[5:].strip()
            if line == b'[DONE]':
                continue
        try:
            frame = json.loads(line)
        except ValueError:
            continue
        if not isinstance(frame, dict):
            continue
        at = time_at(body_arrivals, ends_at)
        if sse:
            frame = ollama_like(frame, sse_final)
        message = frame.get('message') if isinstance(frame.get('message'), dict) else {}
        piece_thinking = message.get('thinking') or ''
        piece_content = message.get('content') or ''
        piece_calls = message.get('tool_calls') or []
        if piece_thinking and first['t_first_thinking'] is None:
            first['t_first_thinking'] = at
        if piece_content and first['t_first_content'] is None:
            first['t_first_content'] = at
        if piece_calls and first['t_first_tool_call'] is None:
            first['t_first_tool_call'] = at
        thinking += len(piece_thinking.encode('utf-8'))
        content += len(piece_content.encode('utf-8'))
        for call in piece_calls if isinstance(piece_calls, list) else []:
            function = call.get('function', {}) if isinstance(call, dict) else {}
            if function.get('name') or not frame.get('sse_piece'):
                tool_names.append(function.get('name'))
            arguments = function.get('arguments')
            calls += len((arguments if isinstance(arguments, str) else json.dumps(arguments, ensure_ascii=False)).encode('utf-8'))
        if frame.get('error') and not message:
            out['error'] = str(frame['error'].get('message') if isinstance(frame['error'], dict) else frame['error'])[:300]
        if frame.get('done'):
            last = frame
    out.update(first)
    out.update({'thinking_bytes': thinking, 'content_bytes': content, 'tool_call_bytes': calls, 'tool_calls': tool_names})
    if last:
        seconds = lambda key: round(last[key] / 1e9, 3) if isinstance(last.get(key), (int, float)) else None
        out.update({
            'done_reason': last.get('done_reason'),
            'prompt_eval_count': last.get('prompt_eval_count'),
            'prompt_cached_count': last.get('prompt_cached_count'),
            'prompt_eval_s': seconds('prompt_eval_duration'),
            'eval_count': last.get('eval_count'),
            'eval_s': seconds('eval_duration'),
            'total_s': seconds('total_duration'),
            'reasoning': last.get('earendel_reasoning'),
        })
    elif body.strip().startswith(b'{') and headers.get('content-type', '').startswith('application/json'):
        try:
            whole = json.loads(b''.join(p for p, _ in body_segments(headers, body)))
            if isinstance(whole, dict) and 'error' in whole:
                out['error'] = str(whole['error'])[:300]
        except ValueError:
            pass
    return out


def record(seq, t_open, request_raw, response_raw, arrivals, t_close, error=None):
    """One relay line: the request, the response and the times (epoch seconds)."""
    row = {'seq': seq, 't_open': round(t_open, 3), 't_first_byte': round(arrivals[0][1], 3) if arrivals else None,
           't_close': round(t_close, 3)}
    row.update(describe_request(request_raw))
    row.update(describe_response(response_raw, arrivals))
    for key in ('t_first_thinking', 't_first_content', 't_first_tool_call'):
        if row.get(key) is not None:
            row[key] = round(row[key], 3)
    if error:
        row['relay_error'] = error
    return row


# The relay -----------------------------------------------------------------------------------

class Relay:
    """Listen on 127.0.0.1:`port` (0 = any free one), relay to `upstream`, append lines to `log`."""

    def __init__(self, upstream, log, port=0):
        parsed = urlparse(upstream)
        self.target = (parsed.hostname or '127.0.0.1', parsed.port or 80)
        self.log = log
        self.lock = threading.Lock()
        self.seq = 0
        self.server = socket.create_server(('127.0.0.1', port))
        self.port = self.server.getsockname()[1]
        self.stopped = threading.Event()
        self.thread = threading.Thread(target=self.serve, daemon=True)

    def start(self):
        self.thread.start()
        return self

    def stop(self):
        self.stopped.set()
        try:
            self.server.close()
        except OSError:
            pass

    def set_log(self, log):
        with self.lock:
            self.log = log

    def serve(self):
        while not self.stopped.is_set():
            try:
                client, _ = self.server.accept()
            except OSError:
                return
            with self.lock:
                self.seq += 1
                seq = self.seq
            threading.Thread(target=self.handle, args=(client, seq), daemon=True).start()

    def handle(self, client, seq):
        t_open = time.time()
        request, response, arrivals, error = bytearray(), bytearray(), [], None
        try:
            upstream = socket.create_connection(self.target, timeout=30)
            upstream.settimeout(None)
        except OSError as exc:
            client.close()
            self.write(record(seq, t_open, b'', b'', [], time.time(), f'upstream: {exc}'))
            return

        def pump_up():
            try:
                while data := client.recv(CHUNK):
                    request.extend(data)
                    upstream.sendall(data)
            except OSError:
                pass
            finally:
                try:
                    upstream.shutdown(socket.SHUT_WR)
                except OSError:
                    pass

        up = threading.Thread(target=pump_up, daemon=True)
        up.start()
        try:
            while data := upstream.recv(CHUNK):
                response.extend(data)
                arrivals.append((len(response), time.time()))
                client.sendall(data)
        except OSError as exc:
            error = f'relay: {exc}'
        finally:
            for sock in (client, upstream):
                try:
                    sock.close()
                except OSError:
                    pass
        up.join(timeout=5)
        self.write(record(seq, t_open, bytes(request), bytes(response), arrivals, time.time(), error))

    def write(self, row):
        with self.lock:
            log = self.log
            if log:
                with open(log, 'a') as handle:
                    handle.write(json.dumps(row, ensure_ascii=False) + '\n')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--upstream', required=True)
    parser.add_argument('--log', required=True)
    parser.add_argument('--port', type=int, default=0)
    args = parser.parse_args(argv)
    relay = Relay(args.upstream, args.log, args.port).start()
    print(f'relay on 127.0.0.1:{relay.port} -> {args.upstream}', flush=True)
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        relay.stop()


if __name__ == '__main__':
    sys.exit(main())

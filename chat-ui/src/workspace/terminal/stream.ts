import { SseParser } from "@/api/sse";
import type { TerminalExit, TerminalOutput } from "@/contract";

export type TerminalStreamOptions = {
  url: string;
  token?: string;
  /** The PTY's bytes, in order, each chunk once. */
  onOutput: (bytes: Uint8Array) => void;
  /** The shell ended; the stream is over. */
  onExit: (code: number) => void;
  /** A 4xx answer: the terminal is gone (closed, or the host restarted). */
  onGone?: (status: number) => void;
  fetcher?: typeof fetch;
  retryMs?: (attempt: number) => number;
};

export function decodeBase64(data: string): Uint8Array {
  const raw = atob(data);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

/**
 * A terminal's output stream (contract §4.3), read with `fetch` so the Bearer reaches it. After a
 * dropped connection it asks again after the last `id` it drew, so nothing is drawn twice or lost.
 */
export class TerminalStream {
  private last: string | null = null;
  private ctrl: AbortController | null = null;
  private stopped = false;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(private o: TerminalStreamOptions) {}

  start() {
    void this.loop();
  }

  stop() {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.ctrl?.abort();
  }

  private async loop() {
    const fetcher = this.o.fetcher ?? fetch.bind(globalThis);
    let attempt = 0;
    while (!this.stopped) {
      this.ctrl = new AbortController();
      try {
        const headers: Record<string, string> = { Accept: "text/event-stream" };
        if (this.last) headers["Last-Event-ID"] = this.last;
        if (this.o.token) headers["Authorization"] = `Bearer ${this.o.token}`;
        const url = this.last ? `${this.o.url}?after=${encodeURIComponent(this.last)}` : this.o.url;
        const res = await fetcher(url, { headers, signal: this.ctrl.signal, credentials: "include", cache: "no-store" });
        if (res.status >= 400 && res.status < 500) {
          this.o.onGone?.(res.status);
          return;
        }
        if (!res.ok || !res.body) throw new Error(`terminal stream answered ${res.status}`);
        const reader = res.body.getReader();
        const parser = new SseParser();
        for (;;) {
          const { value, done } = await reader.read();
          if (done || this.stopped) break;
          for (const e of parser.push(value)) {
            attempt = 0;
            if (e.type === "exit") {
              this.stopped = true;
              this.o.onExit((e.data as TerminalExit).code);
              return;
            }
            if (e.type === "output") {
              if (e.id) this.last = e.id;
              this.o.onOutput(decodeBase64((e.data as TerminalOutput).data));
            }
          }
        }
      } catch {
        if (this.stopped) return;
      }
      if (this.stopped) return;
      attempt++;
      const wait = (this.o.retryMs ?? ((n) => Math.min(5000, 250 * 2 ** Math.min(n, 5))))(attempt);
      await new Promise<void>((r) => (this.timer = setTimeout(r, wait)));
    }
  }
}

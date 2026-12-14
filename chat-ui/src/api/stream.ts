import type { ChatEvent } from "@/contract";
import { SseParser } from "./sse";

export type StreamStatus = "connecting" | "open" | "retrying" | "failed" | "closed";

export type StreamOptions = {
  url: string;
  /** Deliver events after this seq (the snapshot's, or the last one seen); null = live from now,
   *  the stream's position then comes from its `hello`. */
  after: number | null;
  token?: string;
  onEvent: (e: ChatEvent) => void;
  onStatus?: (s: StreamStatus, detail?: string) => void;
  fetcher?: typeof fetch;
  retryMs?: (attempt: number) => number;
};

/**
 * One SSE stream read with `fetch` (chat-protocol §1, §5): reconnects by itself after the last seq
 * it saw, using `?after=` and `Last-Event-ID`. A 4xx answer is final (`failed`): the caller decides.
 */
export class EventStream {
  private after: number | null;
  private ctrl: AbortController | null = null;
  private stopped = true;
  private attempt = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private generation = 0;

  constructor(private o: StreamOptions) {
    this.after = o.after;
  }

  get lastSeq() {
    return this.after;
  }

  start() {
    this.stopped = false;
    void this.loop(++this.generation);
  }

  /** Drop the current connection and open a new one after `seq`. */
  restart(seq: number) {
    this.after = seq;
    this.abort();
    this.stopped = false;
    this.attempt = 0;
    void this.loop(++this.generation);
  }

  stop() {
    this.stopped = true;
    this.generation++;
    this.abort();
    this.o.onStatus?.("closed");
  }

  private abort() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.ctrl?.abort();
    this.ctrl = null;
  }

  private async loop(gen: number) {
    const fetcher = this.o.fetcher ?? fetch.bind(globalThis);
    const live = () => !this.stopped && gen === this.generation;
    while (live()) {
      this.o.onStatus?.(this.attempt ? "retrying" : "connecting");
      const ctrl = new AbortController();
      this.ctrl = ctrl;
      try {
        const headers: Record<string, string> = { Accept: "text/event-stream" };
        if (this.after != null) headers["Last-Event-ID"] = String(this.after);
        if (this.o.token) headers["Authorization"] = `Bearer ${this.o.token}`;
        const sep = this.o.url.includes("?") ? "&" : "?";
        const url = this.after == null ? this.o.url : `${this.o.url}${sep}after=${this.after}`;
        const res = await fetcher(url, { headers, signal: ctrl.signal, credentials: "include", cache: "no-store" });
        if (res.status >= 400 && res.status < 500) {
          this.o.onStatus?.("failed", String(res.status));
          return;
        }
        if (!res.ok || !res.body) throw new Error(`stream answered ${res.status}`);
        const reader = res.body.getReader();
        const parser = new SseParser();
        this.o.onStatus?.("open");
        for (;;) {
          const { value, done } = await reader.read();
          if (done || !live()) break;
          for (const raw of parser.push(value)) {
            const e = raw.data as ChatEvent;
            if (!e || typeof e !== "object") continue;
            if (!e.type && raw.type) (e as { type: string }).type = raw.type;
            if (e.type === "hello" && this.after == null) this.after = e.data.seq;
            if (e.seq != null) {
              if (this.after != null && e.seq <= this.after) continue;
              this.after = e.seq;
            }
            this.attempt = 0;
            this.o.onEvent(e);
            if (!live()) break;
          }
        }
      } catch (err) {
        if (!live()) return;
        this.o.onStatus?.("retrying", err instanceof Error ? err.message : String(err));
      }
      if (!live()) return;
      this.attempt++;
      const wait = (this.o.retryMs ?? defaultRetry)(this.attempt);
      await new Promise<void>((r) => (this.timer = setTimeout(r, wait)));
    }
  }
}

const defaultRetry = (attempt: number) => Math.min(5000, 300 * 2 ** Math.min(attempt, 5));

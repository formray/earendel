/** One server-sent event: its `id:` line (absent on `hello`), `event:` name and parsed `data:`. */
export type SseEvent = { id?: string; type?: string; data: unknown };

/** Incremental SSE parser for a `fetch` body (chat-protocol §5): bytes in, whole events out. */
export class SseParser {
  private decoder = new TextDecoder();
  private buffer = "";
  private id: string | undefined;
  private type: string | undefined;
  private data: string[] = [];

  push(chunk: Uint8Array): SseEvent[] {
    this.buffer += this.decoder.decode(chunk, { stream: true });
    const out: SseEvent[] = [];
    let nl: number;
    while ((nl = this.buffer.search(/\r\n|\n|\r/)) >= 0) {
      const line = this.buffer.slice(0, nl);
      const width = this.buffer.startsWith("\r\n", nl) ? 2 : 1;
      // A lone \r at the end may be the first half of \r\n: wait for the next chunk.
      if (width === 1 && this.buffer[nl] === "\r" && nl === this.buffer.length - 1) break;
      this.buffer = this.buffer.slice(nl + width);
      this.line(line, out);
    }
    return out;
  }

  private line(line: string, out: SseEvent[]) {
    if (line === "") {
      if (this.data.length) {
        try {
          out.push({ id: this.id, type: this.type, data: JSON.parse(this.data.join("\n")) });
        } catch {
          // A malformed event is skipped; the seq check notices anything that mattered.
        }
      }
      this.id = undefined;
      this.type = undefined;
      this.data = [];
      return;
    }
    if (line.startsWith(":")) return;
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    let value = colon < 0 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "id") this.id = value;
    else if (field === "event") this.type = value;
    else if (field === "data") this.data.push(value);
  }
}

import { describe, expect, it } from "vitest";
import { SseParser } from "./sse";

const ev = (seq: number, type: string, data: unknown) =>
  `id: ${seq}\nevent: ${type}\ndata: ${JSON.stringify({ seq, type, at: 1, data })}\n\n`;

describe("SseParser", () => {
  it("parses events split across chunks at any byte", () => {
    const text = `event: hello\ndata: {"type":"hello","at":1,"data":{"protocol":"1.0.2","seq":0}}\n\n` + ev(1, "text.delta", { message_id: "m", index: 0, text: "héllo" });
    const bytes = new TextEncoder().encode(text);
    for (let cut = 1; cut < bytes.length; cut += 7) {
      const p = new SseParser();
      const out = [...p.push(bytes.slice(0, cut)), ...p.push(bytes.slice(cut))];
      expect(out.map((e) => e.type)).toEqual(["hello", "text.delta"]);
      expect(out[1]?.id).toBe("1");
      expect((out[1]?.data as { data: { text: string } }).data.text).toBe("héllo");
    }
  });

  it("ignores comments (keep-alive) and CRLF line ends", () => {
    const p = new SseParser();
    const out = p.push(new TextEncoder().encode(": keep-alive\r\n\r\nid: 2\r\nevent: x\r\ndata: {\"seq\":2}\r\n\r\n"));
    expect(out).toHaveLength(1);
    expect(out[0]?.id).toBe("2");
  });

  it("joins multi-line data with newlines", () => {
    const p = new SseParser();
    const out = p.push(new TextEncoder().encode('data: {"a":\ndata: 1}\n\n'));
    expect(out[0]?.data).toEqual({ a: 1 });
  });

  it("skips an event whose data is not JSON instead of throwing", () => {
    const p = new SseParser();
    expect(p.push(new TextEncoder().encode("data: nope\n\n"))).toEqual([]);
  });
});

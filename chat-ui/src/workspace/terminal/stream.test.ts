import { describe, expect, it } from "vitest";
import { TerminalStream } from "./stream";

const b64 = (s: string) => btoa(s);
const body = (text: string, close = true) =>
  new ReadableStream<Uint8Array>({
    start(c) {
      c.enqueue(new TextEncoder().encode(text));
      if (close) c.close();
    },
  });

describe("TerminalStream", () => {
  it("draws output in order and resumes after the last id it drew", async () => {
    const asked: { url: string; last?: string; auth?: string }[] = [];
    const answers = [
      `id: 1\nevent: output\ndata: {"data":"${b64("$ ls\r\n")}"}\n\nid: 2\nevent: output\ndata: {"data":"${b64("a.py\r\n")}"}\n\n`,
      `id: 3\nevent: output\ndata: {"data":"${b64("$ ")}"}\n\nevent: exit\ndata: {"code":0}\n\n`,
    ];
    const fetcher = (async (url: string, init: RequestInit) => {
      const h = init.headers as Record<string, string>;
      asked.push({ url, last: h["Last-Event-ID"], auth: h["Authorization"] });
      return new Response(body(answers.shift() ?? ""), { status: 200 });
    }) as typeof fetch;
    let text = "";
    const code = await new Promise<number>((done) => {
      new TerminalStream({
        url: "/t/1/stream",
        token: "tok",
        fetcher,
        retryMs: () => 0,
        onOutput: (b) => (text += new TextDecoder().decode(b)),
        onExit: done,
      }).start();
    });
    expect(code).toBe(0);
    expect(text).toBe("$ ls\r\na.py\r\n$ ");
    expect(asked).toEqual([
      { url: "/t/1/stream", last: undefined, auth: "Bearer tok" },
      { url: "/t/1/stream?after=2", last: "2", auth: "Bearer tok" },
    ]);
  });

  it("a 404 means the terminal is gone", async () => {
    const fetcher = (async () => new Response("", { status: 404 })) as unknown as typeof fetch;
    const status = await new Promise<number>((gone) => {
      new TerminalStream({ url: "/t/x/stream", fetcher, onOutput: () => {}, onExit: () => {}, onGone: gone }).start();
    });
    expect(status).toBe(404);
  });
});

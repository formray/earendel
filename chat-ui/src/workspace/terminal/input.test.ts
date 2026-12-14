import { describe, expect, it } from "vitest";
import { inputSender } from "./input";

describe("inputSender", () => {
  it("keeps the order and joins what was typed while a request was on the way", async () => {
    const sent: string[] = [];
    const waits: (() => void)[] = [];
    const send = inputSender((d) => {
      sent.push(d);
      return new Promise<void>((r) => waits.push(r));
    });
    send("l");
    send("s");
    send("\r");
    expect(sent).toEqual(["l"]);
    waits.shift()!();
    await Promise.resolve();
    await Promise.resolve();
    expect(sent).toEqual(["l", "s\r"]);
    waits.shift()!();
    await new Promise((r) => setTimeout(r, 0));
    send("x");
    expect(sent).toEqual(["l", "s\r", "x"]);
  });

  it("goes on after a refused request", async () => {
    const sent: string[] = [];
    let first = true;
    const send = inputSender(async (d) => {
      sent.push(d);
      if (first) {
        first = false;
        throw new Error("gone");
      }
    });
    send("a");
    send("b");
    await new Promise((r) => setTimeout(r, 0));
    expect(sent).toEqual(["a", "b"]);
  });
});

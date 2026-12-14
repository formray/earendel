import { describe, expect, it } from "vitest";
import { atQuery, replaceAt, throttle } from "./mention";

describe("atQuery", () => {
  it("finds the @ word the caret is in", () => {
    expect(atQuery("look at @src/ma", 15)).toEqual({ start: 8, q: "src/ma" });
    expect(atQuery("@", 1)).toEqual({ start: 0, q: "" });
  });

  it("ignores an @ inside a word, such as an e-mail address", () => {
    expect(atQuery("write to me@example.com", 23)).toBeNull();
  });

  it("ends at a space, and needs the caret inside the word", () => {
    expect(atQuery("@main.rs and more", 17)).toBeNull();
    expect(atQuery("@main.rs and more", 4)).toEqual({ start: 0, q: "mai" });
  });
});

describe("replaceAt", () => {
  it("removes the @ word and gives the caret's new place", () => {
    expect(replaceAt("look at @src/ma please", { start: 8, q: "src/ma" })).toEqual({ text: "look at please", caret: 8 });
    expect(replaceAt("@x", { start: 0, q: "x" })).toEqual({ text: "", caret: 0 });
  });
});

describe("throttle", () => {
  it("calls at most once per interval", () => {
    let now = 1000;
    const calls: number[] = [];
    const ping = throttle(() => calls.push(now), 1000, () => now);
    ping();
    now = 1500;
    ping();
    now = 2000;
    ping();
    now = 2100;
    ping();
    expect(calls).toEqual([1000, 2000]);
  });
});

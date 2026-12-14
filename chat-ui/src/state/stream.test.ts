import { describe, expect, it } from "vitest";
import { splitStreaming } from "./stream";

const join = (r: { stable: string[]; tail: string }) => r.stable.join("") + r.tail;

describe("splitStreaming", () => {
  it("freezes every block followed by a new one, keeps the last open", () => {
    const md = "First paragraph.\n\nSecond one.\n\nThird, still coming";
    const r = splitStreaming(md);
    expect(r.stable).toEqual(["First paragraph.\n\n", "Second one.\n\n"]);
    expect(r.tail).toBe("Third, still coming");
    expect(join(r)).toBe(md);
  });

  it("never splits inside a code fence, closed or still open", () => {
    const closed = "```py\nx = 1\n\ny = 2\n```\n\nAfter.";
    expect(splitStreaming(closed).stable).toEqual(["```py\nx = 1\n\ny = 2\n```\n\n"]);
    const open = "Intro.\n\n~~~\nline\n\nmore";
    const r = splitStreaming(open);
    expect(r.stable).toEqual(["Intro.\n\n"]);
    expect(r.tail).toBe("~~~\nline\n\nmore");
  });

  it("never splits display math or an indented continuation of a list item", () => {
    expect(splitStreaming("$$\na\n\nb\n$$\n\nNext").stable).toEqual(["$$\na\n\nb\n$$\n\n"]);
    const list = "1. one\n\n   more of one\n\n2. two";
    const r = splitStreaming(list);
    expect(r.stable).toEqual(["1. one\n\n   more of one\n\n"]);
    expect(r.tail).toBe("2. two");
  });

  it("keeps a block open until something follows its blank line", () => {
    expect(splitStreaming("Only this.\n\n")).toEqual({ stable: [], tail: "Only this.\n\n" });
    expect(splitStreaming("")).toEqual({ stable: [], tail: "" });
  });

  it("gives back the text unchanged, whatever its shape", () => {
    const md = "# Title\n\n- a\n- b\n\n```\ncode\n\n\n```\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n> quote\n\nend";
    expect(join(splitStreaming(md))).toBe(md);
  });
});

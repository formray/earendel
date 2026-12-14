import { describe, expect, it } from "vitest";
import { speechChunks, speechText } from "./speech";

describe("speechText", () => {
  it("reads the words, not the Markdown", () => {
    expect(speechText("## Title\n\nSome **bold** and _soft_ text with `code` and a [link](https://x.y).")).toBe("Title. Some bold and soft text with code and a link.");
  });

  it("names a code block instead of reading it", () => {
    expect(speechText("Run this:\n\n```sh\nnpm test\n```\n\nThen look.", "en")).toBe("Run this: (code block). Then look.");
    expect(speechText("Prova:\n\n```\nx\n```", "it")).toBe("Prova: (blocco di codice).");
  });

  it("reads list items and quotes as sentences", () => {
    expect(speechText("- one\n- two\n\n> a note")).toBe("one. two. a note.");
  });
});

describe("speechChunks (Read Aloud through the host)", () => {
  it("keeps whole sentences together up to the target", () => {
    expect(speechChunks("One. Two! Three? Four.", 10)).toEqual(["One. Two!", "Three?", "Four."]);
  });

  it("never sends more than the host takes: a long sentence is cut between words", () => {
    const long = Array.from({ length: 1200 }, (_, i) => `w${i}`).join(" ");
    const chunks = speechChunks(long);
    expect(chunks.every((c) => c.length <= 4000)).toBe(true);
    expect(chunks.join(" ")).toBe(long);
  });

  it("gives nothing for no words", () => {
    expect(speechChunks("  ")).toEqual([]);
  });
});

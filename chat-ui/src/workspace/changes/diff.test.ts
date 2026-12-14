import { describe, expect, it } from "vitest";
import { diffLines, matchesPath } from "./diff";

describe("diffLines", () => {
  it("numbers context, added and removed lines and leaves the header and notes out", () => {
    const diff = "--- a/main.py\n+++ b/main.py\n@@ -3,3 +3,4 @@ def f():\n x = 1\n-y = 2\n+y = 3\n+z = 4\n w = 5\n\\ No newline at end of file";
    expect(diffLines(diff)).toEqual([
      { kind: "hunk", text: "@@ -3,3 +3,4 @@ def f():" },
      { kind: "context", old: 3, new: 3, text: "x = 1" },
      { kind: "removed", old: 4, text: "y = 2" },
      { kind: "added", new: 4, text: "y = 3" },
      { kind: "added", new: 5, text: "z = 4" },
      { kind: "context", old: 5, new: 6, text: "w = 5" },
    ]);
  });
  it("an unreadable hunk header keeps its line and numbers nothing after it", () => {
    expect(diffLines("@@ nope @@\n+a")).toEqual([{ kind: "hunk", text: "@@ nope @@" }, { kind: "added", new: undefined, text: "a" }]);
  });
  it("reads a new or deleted file's diff that has no hunk header, from line 1", () => {
    expect(diffLines('+print("hi")\n+x = 1\n')).toEqual([
      { kind: "added", new: 1, text: 'print("hi")' },
      { kind: "added", new: 2, text: "x = 1" },
    ]);
    expect(diffLines("-gone\n")).toEqual([{ kind: "removed", old: 1, text: "gone" }]);
  });
  it("reads single-line hunks without counts", () => {
    expect(diffLines("@@ -1 +1 @@\n-a\n+b").map((l) => [l.old, l.new])).toEqual([[undefined, undefined], [1, undefined], [undefined, 1]]);
  });
});

describe("matchesPath", () => {
  it("needs every word, in any case, without accents", () => {
    expect(matchesPath("src/Gioco/città.py", "gioco CITTA")).toBe(true);
    expect(matchesPath("src/gioco/main.py", "gioco test")).toBe(false);
    expect(matchesPath("a", "  ")).toBe(true);
  });
});

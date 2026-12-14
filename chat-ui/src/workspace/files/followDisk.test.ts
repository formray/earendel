import { describe, expect, it } from "vitest";
import type { ProjectFile } from "@/contract";
import { followDisk, type OpenDoc } from "./followDisk";

const file = (o: Partial<ProjectFile> = {}): ProjectFile => ({ path: "a.txt", kind: "text", text: "one", line_ends: "lf", media_type: "text/plain", size: 3, modified: 0, stamp: "s1", writable: true, ...o });
const open = (o: Partial<OpenDoc> = {}): OpenDoc => ({ status: "open", path: "a.txt", file: file(), text: "one", dirty: false, conflict: null, deleted: false, saving: false, refused: null, ...o });

describe("followDisk", () => {
  it("the same version on disk changes nothing", () => {
    const doc = open();
    expect(followDisk(doc, file())).toBe(doc);
  });
  it("the same version that can no longer be written locks without a conflict, even under an edit", () => {
    const r = followDisk(open({ text: "mine", dirty: true }), file({ writable: false }));
    expect(r).toMatchObject({ text: "mine", dirty: true, conflict: null, file: { writable: false } });
  });
  it("a new version replaces an unedited text and becomes a choice under an edit", () => {
    expect(followDisk(open(), file({ stamp: "s2", text: "two" }))).toMatchObject({ text: "two", file: { stamp: "s2" } });
    expect(followDisk(open({ text: "mine", dirty: true }), file({ stamp: "s2", text: "two" }))).toMatchObject({ text: "mine", conflict: { stamp: "s2" } });
  });
});

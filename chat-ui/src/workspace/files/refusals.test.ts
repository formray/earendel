import { describe, expect, it } from "vitest";
import type { ProjectFile } from "@/contract";
import { listRefusal, lockReason, openRefusal, saveRefusal } from "./refusals";

const t = (text: string, vars?: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (_, k: string) => String(vars?.[k] ?? ""));
const file = (o: Partial<ProjectFile> = {}): ProjectFile => ({ path: "a.txt", kind: "text", text: "", line_ends: "lf", media_type: "text/plain", size: 0, modified: 0, stamp: "s", writable: true, ...o });

describe("listRefusal", () => {
  it("says Earendel does not answer when nothing came back", () => {
    expect(listRefusal(t, 0, "unreachable")).toBe("Earendel does not answer. Try again in a few seconds.");
  });
  it("names the code for any other refusal, never the host's raw message", () => {
    expect(listRefusal(t, 500, "internal")).toBe("The project files cannot be read (internal).");
  });
});

describe("openRefusal", () => {
  it("says the file is gone, or that it is not the project's to show", () => {
    expect(openRefusal(t, 404, "not_found")).toBe("This file is no longer in the project.");
    expect(openRefusal(t, 403, "outside_project")).toMatch(/outside the project/);
    expect(openRefusal(t, 403, "restricted")).toMatch(/cannot be shown/);
  });
  it("names the code for any other refusal", () => {
    expect(openRefusal(t, 0, "unreachable")).toBe("Earendel does not answer. Try again in a few seconds.");
    expect(openRefusal(t, 500, "internal")).toBe("The file cannot be opened (internal).");
  });
});

describe("saveRefusal", () => {
  it("explains a busy project, a file that is no longer text and an unknown code", () => {
    expect(saveRefusal(t, "project_busy")).toMatch(/Arc is working/);
    expect(saveRefusal(t, "not_text")).toMatch(/no longer text/);
    expect(saveRefusal(t, "weird")).toBe("Saving failed (weird).");
  });
});

describe("lockReason", () => {
  const open = (f: ProjectFile) => ({ status: "open" as const, path: f.path, file: f, text: "", dirty: false, conflict: null, deleted: false, saving: false, refused: null });
  it("a running job locks first, then the host's own refusal to write", () => {
    expect(lockReason(t, open(file()), true)).toBe("Arc is working on this project");
    expect(lockReason(t, open(file({ writable: false, line_ends: "mixed" })), false)).toBe("Mixed line ends: read only");
    expect(lockReason(t, open(file({ writable: false })), false)).toBe("Read only");
    expect(lockReason(t, open(file()), false)).toBeNull();
  });
});

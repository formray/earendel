import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import type { ProjectEntry, ProjectInfo, ProjectTree } from "@/contract";
import { readProjectTree, type TreeRoutes } from "./readTree";

const file = (path: string): ProjectEntry => ({ name: path.split("/").pop()!, path, kind: "file", openable: false });
const folder = (path: string): ProjectEntry => ({ ...file(path), kind: "folder" });
const level = (path: string, entries: ProjectEntry[], truncated = false): ProjectTree => ({ path, entries, truncated });
const info: ProjectInfo = { name: "demo", dir: "/p/demo", exists: true, busy: false };
const notFound = (code: string) => new ApiError(404, code, "");

function routes(o: { info?: ProjectInfo | Error; folders?: Record<string, ProjectTree | Error> }): TreeRoutes {
  const answer = <T,>(v: T | Error | undefined) => (v instanceof Error ? Promise.reject(v) : v ? Promise.resolve(v) : Promise.reject(notFound("not_found")));
  return { info: () => answer(o.info ?? info), folder: (path) => answer(o.folders?.[path]) };
}

describe("readProjectTree", () => {
  it("reads the project and each open folder, as the host lists them", async () => {
    const r = await readProjectTree(routes({ folders: { "": level("", [folder("src"), file("a.py")]), src: level("src", [file("src/b.py")]) } }), ["", "src"]);
    expect(r).toEqual({ status: "ready", name: "demo", dir: "/p/demo", busy: false, truncated: false, levels: { "": [folder("src"), file("a.py")], src: [file("src/b.py")] } });
  });

  it("names the project by its folder when the host gives no name", async () => {
    const r = await readProjectTree(routes({ info: { ...info, name: null }, folders: { "": level("", []) } }), [""]);
    expect(r).toMatchObject({ name: "demo" });
  });

  it("has no project when the host names no folder, the folder is not on disk, or it answers no_project", async () => {
    expect(await readProjectTree(routes({ info: { ...info, dir: null } }), [""])).toEqual({ status: "none" });
    expect(await readProjectTree(routes({ info: { ...info, exists: false } }), [""])).toEqual({ status: "none" });
    expect(await readProjectTree(routes({ info: notFound("no_project") }), [""])).toEqual({ status: "none" });
  });

  it("an open folder that went away is empty; the top's absence is a failure", async () => {
    const gone = await readProjectTree(routes({ folders: { "": level("", [file("a.py")]) } }), ["", "old"]);
    expect(gone).toMatchObject({ status: "ready", levels: { old: [] } });
    await expect(readProjectTree(routes({ folders: {} }), [""])).rejects.toBeInstanceOf(ApiError);
  });

  it("says a job is running and that a folder holds more than is listed", async () => {
    const r = await readProjectTree(routes({ info: { ...info, busy: true }, folders: { "": level("", [], true) } }), [""]);
    expect(r).toMatchObject({ status: "ready", busy: true, truncated: true });
  });
});

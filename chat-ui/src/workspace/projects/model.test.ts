import { describe, expect, it } from "vitest";
import type { T } from "../undo/plan";
import { dataSummary, leftOutText, parseCloud, parseData, parseProject, parseProjects, parseRecipe, projectDetails, projectRefusal, suggestion } from "./model";

/** English as written, the variables filled in. */
const t: T = (text, vars = {}) => text.replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k] ?? `{${k}}`));

const hash = (c: string) => c.repeat(64);
const data = {
  data_id: "data-" + "a".repeat(32),
  generation: 2,
  original_sha256: hash("b"),
  current: { user_version: 3, sha256: hash("c"), tables: [{ name: "notes", row_count: 1 }, { name: "tags", row_count: 4 }] },
};

describe("parseProject (DeveloperWindow.swift Project.init)", () => {
  it("takes a row of the host's list, the kind defaulting to other", () => {
    expect(parseProject({ project_id: "progetto-30e5585234f5", name: "hello-web", file_count: 2, excluded_count: 1, kind: "web" })).toEqual({
      id: "progetto-30e5585234f5", name: "hello-web", files: 2, excluded: 1, kind: "web", leftOut: [], data: null,
    });
    expect(parseProject({ project_id: "p", name: "n", file_count: 0, excluded_count: 0 })?.kind).toBe("other");
  });

  it("takes a project the chat's jobs made (`chat/<name>`, host 1.18.0); refuses any other path", () => {
    expect(parseProject({ project_id: "chat/hello-f7f919", name: "hello", file_count: 1, excluded_count: 0, kind: "web", conversations: ["c1"] })?.id).toBe("chat/hello-f7f919");
    for (const bad of ["chat/", "chat/..", "chat/a/b", "chat/.x", "chat/Hello", "chat/-x", "chat/a b", "other/x"]) {
      expect(parseProject({ project_id: bad, name: "n", file_count: 1, excluded_count: 0 })).toBeNull();
    }
  });

  it("keeps the import reply's left-out paths with their reasons", () => {
    const p = parseProject({ project_id: "p", name: "n", file_count: 2, excluded_count: 1, excluded: [{ path: ".env", reason: "secret" }, { path: 3 }] });
    expect(p?.leftOut).toEqual([{ path: ".env", reason: "secret" }]);
  });

  it("refuses a row that is not one: bad id, missing counts, fractional or negative numbers, a broken data copy", () => {
    expect(parseProject({ project_id: "../x", name: "n", file_count: 1, excluded_count: 0 })).toBeNull();
    expect(parseProject({ project_id: "p", name: "n", file_count: 1 })).toBeNull();
    expect(parseProject({ project_id: "p", name: "n", file_count: 1.5, excluded_count: 0 })).toBeNull();
    expect(parseProject({ project_id: "p", name: "n", file_count: -1, excluded_count: 0 })).toBeNull();
    expect(parseProject({ project_id: "p", name: "n", file_count: true, excluded_count: 0 })).toBeNull();
    expect(parseProject({ project_id: "p", name: "n", file_count: 1, excluded_count: 0, selected_data: { data_id: "x" } })).toBeNull();
    expect(parseProject(null)).toBeNull();
  });

  it("reads a selected SQLite copy", () => {
    expect(parseProject({ project_id: "p", name: "n", file_count: 1, excluded_count: 0, selected_data: data })?.data).toEqual({
      id: data.data_id, generation: 2, version: 3, tables: [{ name: "notes", rows: 1 }, { name: "tags", rows: 4 }],
    });
  });
});

describe("parseProjects", () => {
  it("is the list sorted by name as Finder sorts, or null when one row is broken", () => {
    const row = (id: string, name: string) => ({ project_id: id, name, file_count: 1, excluded_count: 0 });
    expect(parseProjects({ projects: [row("a", "web 10"), row("b", "web 9"), row("c", "Alpha")] })?.map((p) => p.name)).toEqual(["Alpha", "web 9", "web 10"]);
    expect(parseProjects({ projects: [row("a", "x"), { project_id: "b" }] })).toBeNull();
    expect(parseProjects({})).toBeNull();
  });
});

describe("parseData", () => {
  it("is the copy, null for none, undefined when the reply is not a data state", () => {
    expect(parseData(data)?.version).toBe(3);
    expect(parseData(null)).toBeNull();
    expect(parseData({ ...data, extra: 1 })).toBeUndefined();
    expect(parseData({ ...data, current: { ...data.current, tables: [{ name: "1bad", row_count: 1 }] } })).toBeUndefined();
  });
});

describe("words", () => {
  it("suggests a request worded for the project's kind", () => {
    expect(suggestion(t, "web", "p1")).toBe("Change the page or the backend of the project called p1 …");
    expect(suggestion(t, "python", "p1")).toBe("Change the Python program of the project called p1 …");
    expect(suggestion(t, "other", "p1")).toBe("Change the project called p1 …");
  });

  it("details the selection, with the migration request when a SQLite copy is selected", () => {
    const p = parseProject({ project_id: "p1", name: "n", file_count: 2, excluded_count: 1, kind: "node" })!;
    expect(projectDetails(t, p)).toBe("p1 · Files copied: 2 · Files excluded: 1\nIn the chat: Change the Node backend of the project called p1 …");
    expect(projectDetails(t, { ...p, data: parseData(data)! })).toContain("migrate the selected SQLite copy");
  });

  it("groups what an import left out by reason, in today's order, five names each", () => {
    const rows = [
      ...["a", "b", "c", "d", "e", "f", "g"].map((p) => ({ path: `node_modules/${p}`, reason: "dependencies" })),
      { path: ".env", reason: "secret" },
      { path: "x.bin", reason: "odd" },
    ];
    const { short, full } = leftOutText(t, rows);
    expect(short).toBe(
      "private files (.env, keys, credentials): .env; installed dependencies: node_modules/a, node_modules/b, node_modules/c, node_modules/d, node_modules/e and 2 more; odd: x.bin",
    );
    expect(full.split("\n")[0]).toBe("private files (.env, keys, credentials):");
    expect(full).toContain("  node_modules/g");
    expect(leftOutText(t, [...rows.slice(0, 6)]).short).toMatch(/ and one more$/);
    expect(leftOutText(t, [])).toEqual({ short: "", full: "" });
  });

  it("sums up a SQLite copy: version, tables, generation, the first three counts", () => {
    const d = parseData({ ...data, current: { ...data.current, tables: ["a", "b", "c", "d", "e"].map((name, i) => ({ name, row_count: i })) } })!;
    expect(dataSummary(t, d)).toBe("SQLite · version 3 · 5 tables · generation 2\na: 0 rows · b: 1 row · c: 2 rows · 2 more tables");
    expect(dataSummary(t, { ...d, tables: [{ name: "only", rows: 1 }] })).toBe("SQLite · version 3 · 1 table · generation 2\nonly: 1 row");
  });

  it("says each refusal in plain words, the HTTP status when the reason is unknown", () => {
    expect(projectRefusal(t, 0)).toBe("Local runtime not reachable. Try again when Earendel is available.");
    expect(projectRefusal(t, 403, "native_selection_required")).toMatch(/^Native access to the projects/);
    expect(projectRefusal(t, 400, "not_a_project_folder")).toMatch(/^This folder holds far more than one project/);
    expect(projectRefusal(t, 409, "previous_unavailable")).toBe("The SQLite copy has no previous version to restore yet.");
    expect(projectRefusal(t, 500, "whatever")).toBe("Operation failed (HTTP 500). The runtime did not confirm the result.");
    expect(projectRefusal(t, 500, "toString")).toBe("Operation failed (HTTP 500). The runtime did not confirm the result.");
  });
});

describe("parseRecipe", () => {
  it("is the recipe's text and its three command lines, for this project only", () => {
    const reply = { project_id: "p1", recipe: { commands: { build: { line: "npm run build" }, test: { line: "npm test" } } }, text: "# Project recipe" };
    expect(parseRecipe(reply, "p1")).toEqual({ text: "# Project recipe", commands: { build: "npm run build", test: "npm test", run: "" } });
    expect(parseRecipe(reply, "p2")).toBeNull();
    expect(parseRecipe({ project_id: "p1", recipe: {}, text: 3 }, "p1")).toBeNull();
  });
});

describe("parseCloud", () => {
  it("is each project's consent and folder; a row without them is left out", () => {
    const rows = { projects: [{ project: "p1", folder: "/x/p1", cloud_consent: true }, { project: "p2", folder: "/x/p2", cloud_consent: false }, { project: "p3" }] };
    expect(parseCloud(rows)).toEqual({ p1: { allowed: true, folder: "/x/p1" }, p2: { allowed: false, folder: "/x/p2" } });
    expect(parseCloud(null)).toEqual({});
  });
});

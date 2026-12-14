import { describe, expect, it } from "vitest";
import { parseRepositories } from "./repositories";

// host-workspace's `GET /workspace/repositories` (the coordinator, 2026-12-04): the walk of today's
// WorkspaceSettings.repositories over the host's own roots and excludes, at most 200.

describe("the repositories the host found", () => {
  it("are read as the host sends them", () => {
    expect(parseRepositories({ roots: ["/Users/g/Code"], repositories: [{ name: "earendel", path: "/Users/g/Code/earendel" }], truncated: false })).toEqual({
      roots: ["/Users/g/Code"],
      repositories: [{ name: "earendel", path: "/Users/g/Code/earendel" }],
      truncated: false,
    });
  });

  it("leave out an entry that is not a repository, and refuse an answer that is not the list", () => {
    const r = parseRepositories({ roots: [], repositories: [{ name: "a", path: "/a" }, { name: 3, path: "/b" }, { name: "c" }, "x"], truncated: true });
    expect(r).toEqual({ roots: [], repositories: [{ name: "a", path: "/a" }], truncated: true });
    expect(parseRepositories({ repositories: "none" })).toBeNull();
    expect(parseRepositories(null)).toBeNull();
  });
});

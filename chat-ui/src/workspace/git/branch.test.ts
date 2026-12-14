import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { gitCode, gitErrorText, gitRef, sanitizeBranch } from "./branch";

const words = (s: string) => s;

describe("branch names as git refs (Hermes' gitRef and sanitizeBranch)", () => {
  it("while typing: spaces become dashes, forbidden characters go, runs collapse, a trailing separator stays typeable", () => {
    expect(gitRef("my new feature")).toBe("my-new-feature");
    expect(gitRef("fix: bug #12!")).toBe("fix-bug-12");
    expect(gitRef("a--b//c..d")).toBe("a-b/c.d");
    expect(gitRef("--/.lead")).toBe("lead");
    expect(gitRef("feat/")).toBe("feat/");
    expect(gitRef("v1.")).toBe("v1.");
    expect(gitRef("caffè~^:?*[")).toBe("caff");
  });

  it("as sent: the separators are trimmed at both ends, and nothing usable is empty", () => {
    expect(sanitizeBranch("feat/")).toBe("feat");
    expect(sanitizeBranch("  -my feature.  ")).toBe("my-feature");
    expect(sanitizeBranch("release/1.2")).toBe("release/1.2");
    expect(sanitizeBranch("...///---")).toBe("");
    expect(sanitizeBranch("")).toBe("");
  });
});

describe("git refusals in words", () => {
  it("names the host's codes and shows git's own words for git_refused", () => {
    expect(gitCode(new ApiError(409, "worktree_dirty", ""))).toBe("worktree_dirty");
    expect(gitCode(new Error("x"))).toBeUndefined();
    expect(gitErrorText(new ApiError(423, "project_busy", ""), words, "fallback")).toBe("Arc is working in this folder: wait for it to finish, then try again.");
    expect(gitErrorText(new ApiError(503, "git_missing", ""), words, "fallback")).toBe("Git is not installed on this Mac.");
    expect(gitErrorText(new ApiError(409, "git_refused", "error: Your local changes would be overwritten"), words, "fallback")).toBe("error: Your local changes would be overwritten");
    expect(gitErrorText(new ApiError(500, "http_500", ""), words, "fallback")).toBe("fallback");
  });
});

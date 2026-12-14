import { describe, expect, it } from "vitest";
import { initialsFrom, ownInitials } from "./avatar";

// Today's avatarInitials (Avatars.swift).
describe("avatar initials", () => {
  it("takes the first and last word of the name", () => {
    expect(initialsFrom("Ada Rossi")).toBe("AR");
    expect(initialsFrom("Ada Maria Rossi")).toBe("AR");
    expect(initialsFrom("arc")).toBe("A");
    expect(initialsFrom("  ")).toBe("");
  });

  it("keeps up to two typed letters, upper case, without spaces or signs", () => {
    expect(ownInitials("g.a")).toBe("GA");
    expect(ownInitials("xyz")).toBe("XY");
    expect(ownInitials("é")).toBe("É");
  });
});

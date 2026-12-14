import { beforeEach, describe, expect, it } from "vitest";
import { chipsOf, draftOf, saveChips, saveDraft } from "./drafts";

describe("drafts", () => {
  beforeEach(() => localStorage.clear());

  it("keeps each chat's unsent text apart", () => {
    saveDraft("a", "hello");
    saveDraft(null, "new chat text");
    expect(draftOf("a")).toBe("hello");
    expect(draftOf(null)).toBe("new chat text");
    saveDraft("a", "");
    expect(draftOf("a")).toBe("");
  });

  it("keeps the attached files and referenced chats with the text, per chat", () => {
    saveChips("a", { files: [{ id: "f1", name: "page.html", size: 156 }], refs: [{ conversation_id: "c2", title: "Other" }, { path: "src/main.rs", title: "main.rs" }] });
    expect(chipsOf("a")).toEqual({ files: [{ id: "f1", name: "page.html", size: 156 }], refs: [{ conversation_id: "c2", title: "Other" }, { path: "src/main.rs", title: "main.rs" }] });
    expect(chipsOf("b")).toEqual({ files: [], refs: [] });
    saveChips("a", { files: [], refs: [] });
    expect(localStorage.getItem("earendel.draftChips")).toBe("{}");
  });
});

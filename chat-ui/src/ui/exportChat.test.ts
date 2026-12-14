import { afterEach, describe, expect, it, vi } from "vitest";
import { exportName, saveExport } from "./exportChat";

describe("an exported chat's file name", () => {
  it("is the title without characters a Mac file name refuses, with the format's extension", () => {
    expect(exportName("Build a 3D solar system: sun/planets", "md")).toBe("Build a 3D solar system sun planets.md");
    expect(exportName("   ", "json")).toBe("Chat.json");
    expect(exportName("x".repeat(200), "md")).toBe("x".repeat(80) + ".md");
  });
});

describe("where an exported chat is saved (B10)", () => {
  afterEach(() => void delete (window as { earendelShell?: unknown }).earendelShell);

  it("asks the Mac's save panel to open in Downloads, as 0.5's chat downloads did", async () => {
    // Walk 2026-12-08 row 2.3: Export › Markdown proposed the «attachments» folder.
    const saveFile = vi.fn(() => Promise.resolve("/Users/me/Downloads/Greeter.md"));
    (window as { earendelShell?: unknown }).earendelShell = { saveFile };
    await saveExport("# Greeter", "Greeter", "md", "Export the chat");
    expect(saveFile).toHaveBeenCalledWith(expect.objectContaining({ defaultName: "Greeter.md", start: "downloads", text: "# Greeter" }));
  });
});

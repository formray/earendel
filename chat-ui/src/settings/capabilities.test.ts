import { describe, expect, it } from "vitest";
import { modelTitle, parseCapabilities, replaceTool } from "./capabilities";

// The shape capabilities.rs `payload` answers (fields as CapabilitiesPage.swift reads them).
const page = {
  groups: [
    {
      title: "Files",
      tools: [
        { id: "read_file", title: "Read files", description: "Reads a file of the project.", where: "projects", internet: false, state: "active", switch: false },
        { id: "skill_learning", title: "Learn skills", description: "Keeps what worked.", where: "both", internet: false, state: "off", switch: true },
        { id: "view_image", title: "Look at pictures", description: "Describes a picture.", where: "chat", state: "unavailable", reason: "The vision model is not installed." },
        { title: "no id" },
      ],
    },
    { tools: [] },
  ],
  models: [{ name: "Inkling 2 Mini", quant: "Q8_0", slot_text: "Arc Heavy", context: 262144, loaded: true }, { quant: "Q4" }],
};

describe("capabilities", () => {
  it("reads the groups and tools the host sends, leaving out what has no id or title", () => {
    const c = parseCapabilities(page);
    expect(c.groups.map((g) => g.title)).toEqual(["Files"]);
    expect(c.groups[0]!.tools.map((t) => [t.id, t.place, t.state, t.switchable])).toEqual([
      ["read_file", "projects", "active", false],
      ["skill_learning", "both", "off", true],
      ["view_image", "chat", "unavailable", false],
    ]);
    expect(c.groups[0]!.tools[2]!.reason).toBe("The vision model is not installed.");
  });

  it("reads the models, and says when the engine did not answer", () => {
    expect(parseCapabilities(page).models).toEqual([{ name: "Inkling 2 Mini", quant: "Q8_0", slotText: "Arc Heavy", context: 262144, loaded: true }]);
    expect(modelTitle(parseCapabilities(page).models![0]!)).toBe("Inkling 2 Mini · Q8_0");
    expect(parseCapabilities({ groups: [] }).models).toBeUndefined();
  });

  it("puts the host's answer to a switch in place of the old row", () => {
    const c = parseCapabilities(page);
    const on = { ...c.groups[0]!.tools[1]!, state: "active" as const };
    expect(replaceTool(c, on).groups[0]!.tools[1]!.state).toBe("active");
  });
});

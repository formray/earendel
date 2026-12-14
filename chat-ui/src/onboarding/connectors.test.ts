import { describe, expect, it } from "vitest";
import { suggested } from "./connectors";

describe("suggested", () => {
  const connectors = [{ id: "github", title: "GitHub" }, { id: "atlassian", title: "Jira and Confluence" }, { id: "notion", title: "Notion" }, { id: "sentry", title: "Sentry" }];
  it("suggests the connectors that the Mac's apps and tools point to, in their order", () => {
    expect(suggested(connectors, { apps: ["Notion", "Jira Cloud"], tools: ["git"] })).toEqual(["github", "atlassian", "notion"]);
    expect(suggested(connectors, { apps: ["Notional"], tools: [] })).toEqual([]);
  });
});

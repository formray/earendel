import { describe, expect, it } from "vitest";
import { ago, clientDetail, clientTitle, parseClients } from "./clients";

// Rows as external/clients.rs lists them; times in epoch seconds.
const DAY = 86400;
const NOW = Date.UTC(2026, 11, 4, 12) / 1000;
const rows = {
  clients: [
    { id: "a", name: "Claude Desktop", kind: "mcp", created: NOW - 9 * DAY, approved: NOW - 9 * DAY, last_used: NOW - 3 * DAY },
    { id: "b", name: "Zed", kind: "acp", created: NOW - 2 * DAY, approved: NOW - 2 * DAY, last_used: NOW - 3600 },
    { id: "c", name: "Cursor", created: NOW - 60, code: "K7Q-2M", approved: null },
    { id: "d", name: "Old request", created: NOW - DAY },
    { name: "no id" },
  ],
};

describe("connected apps", () => {
  it("lists approved apps by last use and requests oldest first", () => {
    const c = parseClients(rows);
    expect(c.approved.map((x) => x.id)).toEqual(["b", "a"]);
    expect(c.pending.map((x) => x.id)).toEqual(["d", "c"]);
    expect(clientTitle(c.approved[0]!)).toBe("Zed · editor (ACP)");
    expect(clientTitle(c.pending[1]!)).toBe("Cursor · app (MCP)");
  });

  it("says when each app was connected and last used, or that it waits with its code", () => {
    const c = parseClients(rows);
    expect(clientDetail(c.approved[1]!, NOW * 1000, "en")).toEqual({ text: "Connected on {day} · last used {when}", vars: { day: "Nov 25, 2026", when: "3 days ago" } });
    expect(clientDetail({ ...c.approved[1]!, lastUsed: undefined }, NOW * 1000, "en").text).toBe("Connected on {day} · never used");
    expect(clientDetail(c.pending[1]!, NOW * 1000, "en")).toEqual({ text: "Waiting for your permission since {day} · code {code}", vars: { day: "Dec 4, 2026", code: "K7Q-2M" } });
    expect(clientDetail({ ...c.pending[0]!, created: undefined }, NOW * 1000, "en").text).toBe("Waiting for your permission");
  });

  it("counts time in whole units, in the interface language", () => {
    expect(ago(NOW - 3600, NOW * 1000, "en")).toBe("1 hour ago");
    expect(ago(NOW - 10, NOW * 1000, "en")).toBe("10 seconds ago");
    expect(ago(NOW - DAY, NOW * 1000, "it")).toBe("ieri");
  });
});

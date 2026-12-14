import { describe, expect, it } from "vitest";
import type { Conversation } from "@/contract";
import { emptyApp } from "@/state/app";
import { toArchive } from "./sessions";

const day = 86_400_000;
const now = 100 * day;
const conv = (id: string, ageDays: number, more: Partial<Conversation> = {}): Conversation => ({ id, title: id, created_at: 0, updated_at: now - ageDays * day, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 0, ...more });

describe("auto-archive", () => {
  it("takes chats older than the days, never pinned, archived, shown, working or waiting ones", () => {
    const app = emptyApp();
    for (const c of [conv("old", 40), conv("new", 3), conv("pinned", 40, { pinned: true }), conv("done", 40, { archived: true }), conv("shown", 40), conv("busy", 40), conv("asks", 40)]) app.conversations[c.id] = c;
    app.running = { busy: ["m1"] };
    app.approvals = { a: { id: "a", conversation_id: "asks", status: "pending" } as never };
    expect(toArchive(app, 30, "shown", now)).toEqual(["old"]);
    expect(toArchive(app, 0, null, now)).toEqual([]);
  });

  it("archives at most ten at a time", () => {
    const app = emptyApp();
    for (let i = 0; i < 15; i++) app.conversations[`c${i}`] = conv(`c${i}`, 60);
    expect(toArchive(app, 30, null, now)).toHaveLength(10);
  });
});

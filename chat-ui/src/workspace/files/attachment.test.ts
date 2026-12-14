import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Attachment, Conversation, Job, Message } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { useWorkspace } from "../store";
import { findAttachment, isDocument, openAttachment, useAttachmentDoc } from "./attachment";
import { useFileSelection } from "./selection";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: null, seq: 1 };
const ref = (id: string, name: string, media_type: string, size = 10) => ({ attachment_id: id, name, media_type, size });
const message = { id: "m1", conversation_id: "c1", parent_id: null, role: "user", status: "done", created_at: 1, updated_at: 1, parts: [], attachments: [ref("a1", "notes.md", "text/markdown")] } as unknown as Message;
const job = { id: "j1", conversation_id: "c1", message_id: "m2", project: "p", project_dir: "/p", status: "delivered", started_at: 1, steps: [], changes: [], delivery: { summary: "", files: [ref("a2", "index.html", "text/html"), ref("a3", "shot.png", "image/png")], commands: [], checks: [] } } as unknown as Job;
const shown = () => fromSnapshot({ conversation, messages: [message], jobs: [job], approvals: [], seq: 1 });

/** The host: the attachment's bytes, and the project file at a path (404 when absent). */
function withHost(content: Record<string, string>, files: Record<string, string> = {}) {
  const fetch = vi.fn((_m: string, path: string) => {
    const id = /\/attachments\/(\w+)\/content/.exec(path)?.[1] ?? "";
    return id in content ? Promise.resolve(new Response(content[id])) : Promise.reject(new ApiError(404, "not_found", ""));
  });
  const request = vi.fn((_m: string, path: string) => {
    const p = decodeURIComponent(/[?&]path=([^&]+)/.exec(path)?.[1] ?? "");
    return p in files ? Promise.resolve({ path: p, kind: "text", text: files[p], stamp: "s", size: 1, media_type: "text/plain", writable: true }) : Promise.reject(new ApiError(404, "not_found", ""));
  });
  useStore.setState({ api: { fetch, request } as unknown as ChatApi });
}

describe("isDocument (loader.js: the editor takes text, HTML included)", () => {
  it("is text, markup, code and data; never media, PDF or archives", () => {
    for (const m of ["text/plain", "text/markdown", "text/html", "text/csv", "application/json", "application/xml", "application/javascript", "text/x-python"]) expect(isDocument(m)).toBe(true);
    for (const m of ["image/png", "video/mp4", "audio/mpeg", "application/pdf", "application/zip", "application/octet-stream"]) expect(isDocument(m)).toBe(false);
  });
});

describe("findAttachment", () => {
  it("finds the file in the store, a message or a job's delivery of the shown chat", () => {
    const conv = shown();
    expect(findAttachment("a1", {}, conv)).toMatchObject({ name: "notes.md" });
    expect(findAttachment("a2", {}, conv)).toMatchObject({ name: "index.html" });
    expect(findAttachment("a9", { a9: { id: "a9", name: "x.txt", media_type: "text/plain", size: 3, project_path: "x.txt" } as Attachment }, null)).toMatchObject({ name: "x.txt", project_path: "x.txt" });
    expect(findAttachment("nope", {}, conv)).toBeNull();
  });
});

describe("openAttachment (`open-attachment`)", () => {
  beforeEach(() => {
    location.hash = "#/c/c1";
    useStore.setState({ conv: shown(), attachments: {} });
    useAttachmentDoc.setState({ doc: null });
    useFileSelection.setState({ path: null, open: [] });
    useWorkspace.setState({ open: false });
  });

  it("leaves media, unknown files and very large documents to the chat's own preview", () => {
    withHost({});
    expect(openAttachment("a3")).toBe(false);
    expect(openAttachment("nope")).toBe(false);
    useStore.setState({ attachments: { big: { id: "big", name: "log.txt", media_type: "text/plain", size: 11 * 1024 * 1024 } as Attachment } });
    expect(openAttachment("big")).toBe(false);
    expect(useWorkspace.getState().open).toBe(false);
  });

  it("shows a document read-only in Files, its text from the host", async () => {
    withHost({ a1: "# Notes" });
    expect(openAttachment("a1")).toBe(true);
    expect(useWorkspace.getState().tabs.selected).toBe("files");
    await vi.waitFor(() => expect(useAttachmentDoc.getState().doc).toMatchObject({ status: "ready", name: "notes.md", text: "# Notes", html: false, conversation: "c1" }));
  });

  it("an HTML page is a document the editor can open in the browser", async () => {
    withHost({ a2: "<h1>Hi</h1>" });
    expect(openAttachment("a2")).toBe(true);
    await vi.waitFor(() => expect(useAttachmentDoc.getState().doc).toMatchObject({ status: "ready", html: true }));
  });

  it("opens the project's own file instead when the same path holds the same text (LEARNINGS 2026-12-03)", async () => {
    withHost({ a1: "# Notes" }, { "notes.md": "# Notes" });
    expect(openAttachment("a1")).toBe(true);
    await vi.waitFor(() => expect(useFileSelection.getState().path).toBe("notes.md"));
    expect(useAttachmentDoc.getState().doc).toBeNull();
  });

  it("keeps the attachment when the project file at that path differs", async () => {
    withHost({ a1: "# Notes" }, { "notes.md": "# Other notes" });
    openAttachment("a1");
    await vi.waitFor(() => expect(useAttachmentDoc.getState().doc).toMatchObject({ status: "ready", text: "# Notes" }));
    expect(useFileSelection.getState().path).toBeNull();
  });

  it("says so when the host cannot give the file", async () => {
    withHost({});
    openAttachment("a1");
    await vi.waitFor(() => expect(useAttachmentDoc.getState().doc).toMatchObject({ status: "failed" }));
  });
});

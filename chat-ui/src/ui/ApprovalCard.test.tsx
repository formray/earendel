import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Approval } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { ApprovalCard } from "./ApprovalCard";

const proposal = (over: Partial<Approval> = {}): Approval => ({
  id: "m1",
  conversation_id: "c1",
  kind: "memory",
  status: "pending",
  created_at: 1,
  expires_at: 2, // long past: a memory card has no countdown
  text: "Giuseppe prefers metric units.",
  ...over,
});

function show(a: Approval) {
  const answer = vi.fn((_id: string, body: Record<string, unknown>) => Promise.resolve({ ...a, status: "answered", answer: { ...body, answered_at: 3 } } as Approval));
  useStore.setState({ api: { answer } as unknown as ChatApi, toast: undefined, answered: {}, app: emptyApp(), conv: { conversation: { id: "c1" }, messages: {}, approvals: { [a.id]: a } } } as never);
  render(<ApprovalCard id={a.id} />);
  return answer;
}

describe("a memory proposal in the chat (protocol 1.30.0)", () => {
  afterEach(cleanup);

  it("Remember confirms the proposal as written, with no countdown", async () => {
    const answer = show(proposal());
    expect(screen.queryByText(/left|Expiring/)).toBeNull();
    expect(screen.getByText("Unanswered, it waits for you on the Memory page.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(answer).toHaveBeenCalled());
    const body = answer.mock.calls[0]![1];
    expect(body.allow).toBe(true);
    expect(body.text).toBeUndefined();
    await screen.findByText("Remembered");
  });

  it("the person rewords it before confirming, and the reworded text is what is kept", async () => {
    const answer = show(proposal());
    fireEvent.change(screen.getByRole("textbox", { name: "What Arc will remember" }), { target: { value: "Giuseppe uses metric units, always." } });
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(answer).toHaveBeenCalled());
    expect(answer.mock.calls[0]![1]).toMatchObject({ allow: true, text: "Giuseppe uses metric units, always." });
    await screen.findByText("Remembered");
    expect(screen.getByText("Giuseppe uses metric units, always.")).toBeTruthy();
  });

  it("Do not remember removes it", async () => {
    const answer = show(proposal());
    fireEvent.click(screen.getByRole("button", { name: "Do not remember" }));
    await waitFor(() => expect(answer.mock.calls[0]![1]).toMatchObject({ allow: false }));
    await screen.findByText("Not remembered");
  });

  it.each([
    ["a full memory (409 full): today's Memory page sentence", new ApiError(409, "full", "the memory proposal: full"), "The memory is full: remove or shorten an entry before adding more."],
    ["a host that could not save it (500): the page's sentence, never the host's words", new ApiError(500, "storage", "the memory proposal: full"), "The memory could not be saved. Try again."],
  ])("Remember refused by %s, and the card still asks", async (_, refusal, said) => {
    const answer = show(proposal());
    answer.mockImplementationOnce(() => Promise.reject(refusal));
    fireEvent.click(screen.getByRole("button", { name: "Remember" }));
    await waitFor(() => expect(useStore.getState().toast?.text).toBe(said));
    expect(screen.getByRole("button", { name: "Remember" })).toBeTruthy();
  });

  it("left unanswered, it says where it waits and opens the Memory page", () => {
    show(proposal({ status: "expired" }));
    expect(screen.getByText("Waiting on the Memory page")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Waiting on the Memory page/ }));
    fireEvent.click(screen.getByRole("button", { name: "Open Memory" }));
    expect(location.hash).toBe("#/memory");
  });
});

describe("personal browser sign-in", () => {
  afterEach(cleanup);
  const card = (over: Partial<Approval> = {}) => proposal({
    id: "sign-in",
    kind: "question",
    reason: "browser_sign_in",
    question: "Ready to read this page?",
    options: ["Close without reading", "Read the page"],
    expires_at: Date.now() + 60_000,
    text: undefined,
    ...over,
  });

  it.each([0, 1])("offers only explicit choices and sends index %i without text", async (choice) => {
    const answer = show(card({ id: `sign-in-${choice}` }));
    const buttons = screen.getAllByRole("button");
    expect(buttons.map(b => b.textContent)).toEqual(["Close without reading", "Read the page"]);
    expect(screen.queryByRole("textbox")).toBeNull();
    fireEvent.click(buttons[choice]!);
    await waitFor(() => expect(answer).toHaveBeenCalledTimes(1));
    expect(answer.mock.calls[0]![1]).toEqual({ answer_id: expect.any(String), choice });
    await waitFor(() => expect(screen.getAllByRole("button")).toHaveLength(1));
  });

  it("does not echo free text from a stale or malformed answer", () => {
    show(card({ status: "answered", answer: { text: "unexpected content", answered_at: 4 } }));
    expect(screen.queryByText("unexpected content")).toBeNull();
  });

  it("ordinary questions still allow a written answer and delegation", () => {
    show(card({ reason: undefined }));
    expect(screen.getByRole("textbox")).toBeTruthy();
    expect(screen.getByRole("button", { name: "You decide" })).toBeTruthy();
  });
});

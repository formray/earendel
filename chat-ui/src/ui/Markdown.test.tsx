import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { onCommand } from "@/frame/shell";
import { Markdown } from "./Markdown";

describe("Markdown while the answer arrives", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("shows the first text in an initially empty part in the same render", () => {
    vi.useFakeTimers();
    const { container, rerender } = render(<Markdown text="" streaming />);
    rerender(<Markdown text="Hello" streaming />);
    expect(container.textContent).toBe("Hello");
  });

  it("never repeats a finished paragraph in the next block, even with a pending update", () => {
    vi.useFakeTimers();
    const { container, rerender } = render(<Markdown text="First" streaming />);
    rerender(<Markdown text="First." streaming />);
    rerender(<Markdown text={"First.\n\nSecond"} streaming />);
    const paragraphs = () => Array.from(container.querySelectorAll("p"), (p) => p.textContent);
    expect(paragraphs()).toEqual(["First.", "Second"]);
    act(() => vi.advanceTimersByTime(300));
    expect(paragraphs()).toEqual(["First.", "Second"]);
  });

  it("counts time spent waiting for the next chunk toward the drawing interval", () => {
    vi.useFakeTimers();
    const { container, rerender } = render(<Markdown text="A" streaming />);
    act(() => vi.advanceTimersByTime(300));
    rerender(<Markdown text="A new word" streaming />);
    act(() => vi.advanceTimersByTime(1));
    expect(container.textContent).toBe("A new word");
  });

  it("coalesces a burst and immediately shows the definitive text when the turn ends", () => {
    vi.useFakeTimers();
    const { container, rerender } = render(<Markdown text="One" streaming />);
    rerender(<Markdown text="One two" streaming />);
    rerender(<Markdown text="One two three" streaming />);
    expect(container.textContent).toBe("One");
    act(() => vi.advanceTimersByTime(300));
    expect(container.textContent).toBe("One two three");
    rerender(<Markdown text="One two three four" streaming />);
    rerender(<Markdown text="Complete." />);
    act(() => vi.advanceTimersByTime(300));
    expect(container.textContent).toBe("Complete.");
  });
});

describe("links in Arc's answer", () => {
  afterEach(cleanup);

  it("answers the host's «Review or undo» itself, and leaves an ordinary link to the browser", () => {
    const undo = vi.fn();
    const off = onCommand("undo-job", undo);
    render(<Markdown text="**2 files** · [Review or undo](/earendel/open-undo) · [docs](https://example.com/docs)" />);
    const own = screen.getByRole("link", { name: "Review or undo" });
    expect(fireEvent.click(own)).toBe(false); // default prevented: the page does not load the path
    expect(undo).toHaveBeenCalledOnce();
    const other = screen.getByRole("link", { name: "docs" });
    other.addEventListener("click", (e) => e.preventDefault()); // jsdom would navigate otherwise
    fireEvent.click(other);
    expect(other.getAttribute("target")).toBe("_blank");
    expect(undo).toHaveBeenCalledOnce();
    off();
  });
});

describe("line breaks in Arc's answer", () => {
  afterEach(cleanup);

  it("draws a single newline as a line break, as 0.5's chat did", () => {
    const { container } = render(<Markdown text={"a\nb"} />);
    expect(container.querySelectorAll("p")).toHaveLength(1);
    expect(container.querySelectorAll("p br")).toHaveLength(1);
  });

  it("leaves code blocks and tables as they are", () => {
    const { container } = render(<Markdown text={"```\none\ntwo\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |"} />);
    expect(container.querySelector("code")?.textContent).toBe("one\ntwo");
    expect(container.querySelectorAll("br")).toHaveLength(0);
    expect(container.querySelectorAll("td")).toHaveLength(2);
  });
});

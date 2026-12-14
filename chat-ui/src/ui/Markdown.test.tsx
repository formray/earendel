import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { onCommand } from "@/frame/shell";
import { Markdown } from "./Markdown";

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

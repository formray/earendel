import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { afterSlide, Collapse, lockedWidth, slidingNow, useSlideLock } from "./Collapse";

const box = () => document.querySelector<HTMLElement>("[data-collapse]");
const track = () => box()?.style.gridTemplateColumns;

function reduce(on: boolean) {
  vi.stubGlobal("matchMedia", (q: string) => ({ matches: on && q.includes("reduce"), media: q, addEventListener() {}, removeEventListener() {} }));
}

describe("Collapse: the sidebar, side panel and terminal slide open and closed", () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    delete document.documentElement.dataset.reduceMotion;
  });

  it("slides: closing keeps the content until its edge has moved, takes no clicks meanwhile, then unmounts it", () => {
    reduce(false);
    const { rerender } = render(<Collapse open><p>Chats</p></Collapse>);
    expect(track()).toBe("1fr");
    rerender(<Collapse open={false}><p>Chats</p></Collapse>);
    expect(track()).toBe("0fr");
    expect(screen.getByText("Chats")).toBeTruthy();
    expect(box()?.hasAttribute("inert")).toBe(true);
    expect(box()?.style.transitionDuration).toBe("var(--motion-panel-out)");
    fireEvent.transitionEnd(box()!);
    expect(screen.queryByText("Chats")).toBeNull();
  });

  it("opens from a drawn 0fr to 1fr, so the browser has an edge to slide from; it can be typed into at once", async () => {
    reduce(false);
    const { rerender } = render(<Collapse open={false}><input aria-label="Search" /></Collapse>);
    expect(box()).toBeNull();
    rerender(<Collapse open><input aria-label="Search" /></Collapse>);
    expect(track()).toBe("0fr");
    expect(box()?.hasAttribute("inert")).toBe(false);
    screen.getByLabelText("Search").focus();
    expect(document.activeElement).toBe(screen.getByLabelText("Search"));
    await act(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    await act(() => new Promise((r) => requestAnimationFrame(r)));
    expect(track()).toBe("1fr");
    expect(box()?.style.transitionDuration).toBe("var(--motion-panel)");
  });

  it("gone after the longest panel time even if no transitionend comes (a hidden tab)", () => {
    reduce(false);
    vi.useFakeTimers();
    const { rerender } = render(<Collapse open><p>Files</p></Collapse>);
    rerender(<Collapse open={false}><p>Files</p></Collapse>);
    act(() => vi.advanceTimersByTime(400));
    expect(screen.queryByText("Files")).toBeNull();
  });

  it("keep: a Files view with an unsaved edit stays mounted, hidden, once closed", () => {
    reduce(false);
    const { rerender } = render(<Collapse open keep><textarea defaultValue="draft" /></Collapse>);
    rerender(<Collapse open={false} keep><textarea defaultValue="draft" /></Collapse>);
    fireEvent.transitionEnd(box()!);
    expect(box()?.hidden).toBe(true);
    expect(screen.getByDisplayValue("draft")).toBeTruthy();
  });

  it("the chat column keeps its line breaks while a column beside it slides: locked at its narrower width, let go at the end", () => {
    reduce(false);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(330);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
    function Page({ open }: { open: boolean }) {
      const main = useRef<HTMLElement>(null);
      useSlideLock(main);
      return (
        <>
          <Collapse open={open}><nav>Chats</nav></Collapse>
          <main ref={main} style={{ maxWidth: lockedWidth("48rem") }} />
        </>
      );
    }
    const { rerender } = render(<Page open={false} />);
    const lock = () => document.querySelector("main")!.style.getPropertyValue("--column-lock");
    rerender(<Page open />);
    expect(lock()).toBe("570px");
    fireEvent.transitionEnd(box()!);
    expect(lock()).toBe("");
    rerender(<Page open={false} />);
    expect(lock()).toBe("900px");
    fireEvent.transitionEnd(box()!);
    expect(lock()).toBe("");
    expect(document.querySelector("main")!.getAttribute("style")).toContain("min(48rem, var(--column-lock, 48rem))");
    vi.restoreAllMocks();
  });

  it("what would redraw on each frame of a slide (the message list's size, a terminal's columns) waits for its end", () => {
    reduce(false);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(330);
    const { rerender } = render(<Collapse open={false}><nav>Chats</nav></Collapse>);
    const fit = vi.fn();
    afterSlide(fit);
    expect(fit).toHaveBeenCalledTimes(1);
    rerender(<Collapse open><nav>Chats</nav></Collapse>);
    expect(slidingNow()).toBe(true);
    afterSlide(fit);
    expect(fit).toHaveBeenCalledTimes(1);
    fireEvent.transitionEnd(box()!);
    expect(slidingNow()).toBe(false);
    expect(fit).toHaveBeenCalledTimes(2);
    vi.restoreAllMocks();
  });

  it("reads a duration token in ms whether it is written «220ms» or, as the build writes it, «.22s»", async () => {
    const { tokenMs } = await import("./Collapse");
    document.documentElement.style.setProperty("--t-a", "220ms");
    document.documentElement.style.setProperty("--t-b", ".22s");
    expect(tokenMs("--t-a", 1)).toBe(220);
    expect(tokenMs("--t-b", 1)).toBe(220);
    expect(tokenMs("--t-none", 7)).toBe(7);
  });

  it.each([
    ["the Mac asks for reduced motion", () => reduce(true)],
    ["Settings › Appearance «Reduce animations» is on", () => (reduce(false), (document.documentElement.dataset.reduceMotion = "true"))],
  ])("reduced motion (%s): opens fully and closes at once, no 0fr frame, no wait", (_, set) => {
    set();
    const { rerender } = render(<Collapse open={false}><p>Terminal</p></Collapse>);
    rerender(<Collapse open><p>Terminal</p></Collapse>);
    expect(track()).toBe("1fr");
    rerender(<Collapse open={false}><p>Terminal</p></Collapse>);
    expect(screen.queryByText("Terminal")).toBeNull();
    rerender(<Collapse open><p>Terminal</p></Collapse>);
    expect(track()).toBe("1fr");
  });
});

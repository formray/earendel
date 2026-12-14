import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { runCommand } from "@/frame/shell";
import { CodeEditor } from "./CodeEditor";

afterEach(cleanup);

const editor = (onToggleWrap = vi.fn()) =>
  render(<CodeEditor docKey="a" name="index.html" text={"one\ntwo\nthree\n"} readOnly={false} wrap={false} onEdit={vi.fn()} onSave={vi.fn()} onToggleWrap={onToggleWrap} />);

describe("the Edit menu in the file editor", () => {
  it("answers Find, Go to Line and Wrap when the editor has the focus, and passes them on otherwise", () => {
    // rc.11: the shell's menu takes ⌘F ⌘G ⌘L ⌥⌘Z before the page and nothing handled them: the keys did nothing.
    const wrap = vi.fn();
    const { container } = editor(wrap);
    expect(runCommand("editor-go-to-line")).toBe(false);
    act(() => (container.querySelector(".cm-content") as HTMLElement).focus());
    act(() => void expect(runCommand("editor-go-to-line")).toBe(true));
    expect(container.querySelector(".cm-goto-line")).not.toBeNull();
    act(() => (container.querySelector(".cm-content") as HTMLElement).focus());
    act(() => void expect(runCommand("find")).toBe(true));
    expect(container.querySelector(".cm-search")).not.toBeNull();
    act(() => (container.querySelector(".cm-content") as HTMLElement).focus());
    act(() => void expect(runCommand("editor-wrap")).toBe(true));
    expect(wrap).toHaveBeenCalledTimes(1);
  });
});

describe("the editor's find, replace and go-to-line fields", () => {
  it("take the text as typed: no autocorrect, autocapitalisation or spelling", () => {
    // rc.12: «renderer» typed in the find field became «Renderer» (macOS's corrections in the web view).
    const { container } = editor();
    const content = container.querySelector(".cm-content") as HTMLElement;
    act(() => content.focus());
    act(() => void runCommand("find"));
    act(() => content.focus());
    act(() => void runCommand("editor-go-to-line"));
    const fields = [...container.querySelectorAll<HTMLInputElement>(".cm-panels input.cm-textfield")];
    expect(fields.map((f) => f.name).sort()).toEqual(["line", "replace", "search"]);
    for (const f of fields) {
      expect([f.name, f.getAttribute("autocorrect"), f.getAttribute("autocapitalize"), f.getAttribute("spellcheck"), f.getAttribute("autocomplete")]).toEqual([f.name, "off", "off", "false", "off"]);
    }
  });
});


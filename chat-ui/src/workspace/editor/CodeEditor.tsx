import { useEffect, useRef } from "react";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { findNext, findPrevious, gotoLine, highlightSelectionMatches, openSearchPanel, search, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState } from "@codemirror/state";
import {
  drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers, rectangularSelection,
} from "@codemirror/view";
import { tagHighlighter, tags as tg } from "@lezer/highlight";
import { onCommand } from "@/frame/shell";
import { useLang } from "@/i18n/i18n";
import "./editor.css";
import { languageExtension, languageOf, phrasesFor } from "./languages";

/** One class per token kind, coloured by editor.css (the same kinds as today's editor). */
const highlighter = tagHighlighter([
  { tag: [tg.keyword, tg.controlKeyword, tg.definitionKeyword, tg.moduleKeyword, tg.operatorKeyword, tg.modifier], class: "tok-keyword" },
  { tag: [tg.string, tg.special(tg.string), tg.regexp, tg.escape, tg.character, tg.attributeValue], class: "tok-string" },
  { tag: [tg.comment, tg.lineComment, tg.blockComment, tg.docComment], class: "tok-comment" },
  { tag: [tg.number, tg.integer, tg.float], class: "tok-number" },
  { tag: [tg.typeName, tg.className, tg.namespace, tg.standard(tg.typeName)], class: "tok-type" },
  { tag: [tg.function(tg.variableName), tg.function(tg.propertyName), tg.function(tg.definition(tg.variableName)), tg.macroName], class: "tok-function" },
  { tag: [tg.bool, tg.null, tg.atom, tg.self, tg.unit, tg.constant(tg.variableName), tg.standard(tg.variableName)], class: "tok-constant" },
  { tag: [tg.propertyName, tg.attributeName, tg.labelName, tg.definition(tg.propertyName)], class: "tok-property" },
  { tag: [tg.tagName, tg.angleBracket], class: "tok-tag" },
  { tag: [tg.meta, tg.processingInstruction, tg.documentMeta, tg.annotation], class: "tok-meta" },
  { tag: tg.heading, class: "tok-heading" },
  { tag: [tg.link, tg.url], class: "tok-link" },
  { tag: tg.emphasis, class: "tok-emphasis" },
  { tag: tg.strong, class: "tok-strong" },
  { tag: tg.invalid, class: "tok-invalid" },
]);

const theme = EditorView.theme({
  "&": { height: "100%", fontSize: "12.5px", color: "var(--code-text)", backgroundColor: "var(--code-background)" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.55" },
  ".cm-gutters": { backgroundColor: "var(--code-gutter)", color: "var(--code-gutter-text)", border: "none" },
  ".cm-activeLine": { backgroundColor: "var(--code-active-line)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--code-active-line)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": { backgroundColor: "var(--code-selection) !important" },
  ".cm-selectionMatch, .cm-searchMatch": { backgroundColor: "var(--code-match)" },
  ".cm-cursor": { borderLeftColor: "var(--code-text)" },
  ".cm-panels": { backgroundColor: "var(--panel)", color: "var(--ink)", borderColor: "var(--line)" },
  // ⌘F's bar and ⌘L's line field in the app's look (6c on 5178: CodeMirror's stock bar had no styling).
  ".cm-panel.cm-search, .cm-panel.cm-gotoLine, .cm-panel.cm-goto-line": { padding: "6px 8px", fontSize: "12px", fontFamily: "var(--font-sans, system-ui)" },
  ".cm-panels input, .cm-panels button, .cm-panels label": { fontSize: "12px", fontFamily: "inherit", color: "var(--ink)" },
  ".cm-textfield": { backgroundColor: "var(--raised)", border: "1px solid var(--edge)", borderRadius: "6px", padding: "3px 7px", outline: "none" },
  ".cm-textfield:focus": { borderColor: "var(--accent)" },
  ".cm-button": { backgroundColor: "var(--raised)", backgroundImage: "none", border: "1px solid var(--edge)", borderRadius: "999px", padding: "2px 10px" },
  ".cm-button:hover": { backgroundColor: "var(--panel)" },
  ".cm-panel.cm-search label": { color: "var(--muted)", display: "inline-flex", alignItems: "center", gap: "4px" },
  ".cm-panel.cm-search input[type=checkbox]": { accentColor: "var(--accent)", margin: "0" },
  ".cm-panel button[name=close]": { color: "var(--faint)", fontSize: "16px", padding: "0 4px", right: "6px" },
  "&.cm-focused": { outline: "none" },
});

/** A text set from outside (the file changed on disk): not the person's edit. */
const external = Annotation.define<boolean>();

export type CodeEditorProps = {
  /** The document's identity: a new one starts clean at the top. */
  docKey: string;
  name: string;
  text: string;
  readOnly: boolean;
  wrap: boolean;
  onEdit: (text: string) => void;
  onSave: () => void;
  onToggleWrap: () => void;
};

/**
 * CodeMirror 6 as today's editor configures it: line numbers, fold gutter, active line, brackets,
 * rectangular selection, matches, history, Tab indents four spaces; ⌘F find, ⌘G / ⇧⌘G next and
 * previous, ⌘L go to line, ⌥⌘Z wrap, ⌘S save. A new `text` with the same `docKey` replaces the
 * document keeping the cursor (the file changed on disk and nothing was edited).
 */
export function CodeEditor({ docKey, name, text, readOnly, wrap, onEdit, onSave, onToggleWrap }: CodeEditorProps) {
  const lang = useLang();
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const parts = useRef({ language: new Compartment(), readOnly: new Compartment(), wrap: new Compartment(), phrases: new Compartment() });
  const handlers = useRef({ onEdit, onSave, onToggleWrap });
  /** What a new document starts with; read when `docKey` changes. */
  const initial = useRef({ text, name, readOnly, wrap, lang });
  useEffect(() => {
    handlers.current = { onEdit, onSave, onToggleWrap };
    initial.current = { text, name, readOnly, wrap, lang };
  });

  useEffect(() => {
    const c = parts.current;
    const { text, name, readOnly, wrap, lang } = initial.current;
    const state = EditorState.create({
      doc: text,
      extensions: [
        lineNumbers(), highlightActiveLineGutter(), foldGutter(), highlightSpecialChars(), history(), drawSelection(), indentOnInput(), bracketMatching(),
        rectangularSelection(), highlightActiveLine(), highlightSelectionMatches(), search({ top: true }), syntaxHighlighting(highlighter), indentUnit.of("    "), theme,
        keymap.of([
          { key: "Mod-s", run: () => (handlers.current.onSave(), true) },
          { key: "Mod-l", run: gotoLine },
          { key: "Alt-Mod-z", run: () => (handlers.current.onToggleWrap(), true) },
          ...searchKeymap, ...foldKeymap, ...historyKeymap, ...defaultKeymap, indentWithTab,
        ]),
        c.language.of(languageExtension(languageOf(name))),
        c.readOnly.of(EditorState.readOnly.of(readOnly)),
        c.wrap.of(wrap ? EditorView.lineWrapping : []),
        c.phrases.of(EditorState.phrases.of(phrasesFor(lang))),
        // The find, replace and go-to-line fields take the text as typed (rc.12: macOS's corrections turned
        // «renderer» into «Renderer» in the find field). CodeMirror makes them without these attributes.
        EditorView.updateListener.of((u) => {
          for (const f of u.view.dom.querySelectorAll<HTMLInputElement>(".cm-panels input.cm-textfield")) {
            if (f.getAttribute("autocorrect") === "off") continue;
            for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) f.setAttribute(a, "off");
            f.setAttribute("spellcheck", "false");
          }
        }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged && !u.transactions.some((tr) => tr.annotation(external))) handlers.current.onEdit(u.state.sliceDoc());
        }),
      ],
    });
    const v = new EditorView({ state, parent: box.current! });
    view.current = v;
    // The Edit menu's Find, Find Next/Previous, Go to Line and Wrap (⌘F ⌘G ⇧⌘G ⌘L ⌥⌘Z): the shell's menu takes
    // those keys before the page, so they arrive as commands; the editor with the focus answers, any other
    // passes them on (rc.11: none answered, the keys did nothing).
    const focused = () => v.hasFocus || v.dom.contains(document.activeElement);
    const when = (run: (view: EditorView) => boolean) => () => (focused() ? void run(v) : false);
    const off = [
      onCommand("find", when(openSearchPanel)),
      onCommand("editor-find-next", when(findNext)),
      onCommand("editor-find-previous", when(findPrevious)),
      onCommand("editor-go-to-line", when(gotoLine)),
      onCommand("editor-wrap", () => (focused() ? void handlers.current.onToggleWrap() : false)),
    ];
    return () => {
      off.forEach((o) => o());
      v.destroy();
      view.current = null;
    };
  }, [docKey]);

  useEffect(() => {
    const v = view.current;
    if (!v || v.state.sliceDoc() === text) return;
    const head = Math.min(v.state.selection.main.head, text.length);
    v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: text }, selection: { anchor: head }, annotations: external.of(true) });
  }, [text]);

  useEffect(() => {
    const c = parts.current;
    view.current?.dispatch({
      effects: [
        c.readOnly.reconfigure(EditorState.readOnly.of(readOnly)),
        c.wrap.reconfigure(wrap ? EditorView.lineWrapping : []),
        c.phrases.reconfigure(EditorState.phrases.of(phrasesFor(lang))),
      ],
    });
  }, [readOnly, wrap, lang]);

  return <div ref={box} className="h-full min-h-0 overflow-hidden" />;
}

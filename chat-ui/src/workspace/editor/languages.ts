import { cpp } from "@codemirror/lang-cpp";
import { css } from "@codemirror/lang-css";
import { go } from "@codemirror/lang-go";
import { html } from "@codemirror/lang-html";
import { java } from "@codemirror/lang-java";
import { javascript } from "@codemirror/lang-javascript";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { python } from "@codemirror/lang-python";
import { rust } from "@codemirror/lang-rust";
import { sql } from "@codemirror/lang-sql";
import { xml } from "@codemirror/lang-xml";
import { yaml } from "@codemirror/lang-yaml";
import { StreamLanguage } from "@codemirror/language";
import { ruby } from "@codemirror/legacy-modes/mode/ruby";
import { shell } from "@codemirror/legacy-modes/mode/shell";
import { swift } from "@codemirror/legacy-modes/mode/swift";
import { toml } from "@codemirror/legacy-modes/mode/toml";
import type { Extension } from "@codemirror/state";

/** Today's editor's 18 languages (packaging/code-editor/editor.src.js). */
const LANGUAGES = {
  javascript: () => javascript({ jsx: true }),
  typescript: () => javascript({ jsx: true, typescript: true }),
  python: () => python(),
  json: () => json(),
  html: () => html(),
  css: () => css(),
  sql: () => sql(),
  markdown: () => markdown(),
  cpp: () => cpp(),
  go: () => go(),
  java: () => java(),
  xml: () => xml(),
  rust: () => rust(),
  yaml: () => yaml(),
  swift: () => StreamLanguage.define(swift),
  shell: () => StreamLanguage.define(shell),
  toml: () => StreamLanguage.define(toml),
  ruby: () => StreamLanguage.define(ruby),
} satisfies Record<string, () => Extension>;

export type LanguageId = keyof typeof LANGUAGES;

const EXTENSIONS: Record<string, LanguageId> = {
  js: "javascript", mjs: "javascript", cjs: "javascript", jsx: "javascript",
  ts: "typescript", mts: "typescript", cts: "typescript", tsx: "typescript",
  py: "python", pyi: "python", pyw: "python",
  json: "json", jsonl: "json", webmanifest: "json", json5: "json",
  html: "html", htm: "html", xhtml: "html", vue: "html", svelte: "html",
  css: "css", scss: "css", less: "css",
  sql: "sql",
  md: "markdown", markdown: "markdown", mdx: "markdown",
  c: "cpp", h: "cpp", cc: "cpp", cpp: "cpp", cxx: "cpp", hpp: "cpp", hh: "cpp", hxx: "cpp", m: "cpp", mm: "cpp", ino: "cpp",
  go: "go",
  java: "java",
  xml: "xml", plist: "xml", svg: "xml", xsd: "xml", xsl: "xml", storyboard: "xml", xib: "xml", csproj: "xml",
  rs: "rust",
  yml: "yaml", yaml: "yaml",
  swift: "swift",
  sh: "shell", bash: "shell", zsh: "shell", command: "shell", ksh: "shell",
  toml: "toml",
  rb: "ruby", rake: "ruby", gemspec: "ruby",
};

const NAMES: Record<string, LanguageId> = {
  ".bashrc": "shell", ".zshrc": "shell", ".profile": "shell", ".bash_profile": "shell", ".zprofile": "shell", ".envrc": "shell",
  gemfile: "ruby", rakefile: "ruby", podfile: "ruby", "cargo.lock": "toml", pipfile: "toml",
};

/** The language for a file name («main.py» → python), or null: shown plain, with its gutter. */
export function languageOf(name: string): LanguageId | null {
  const base = (name.split("/").pop() ?? "").toLowerCase();
  if (NAMES[base]) return NAMES[base];
  const dot = base.lastIndexOf(".");
  if (dot <= 0 && !base.startsWith(".")) return null;
  return EXTENSIONS[base.slice(dot + 1)] ?? null;
}

export const languageExtension = (id: LanguageId | null): Extension => (id ? LANGUAGES[id]() : []);

/** CodeMirror's own words in Italian, as today's editor has them. */
export const PHRASES_IT: Record<string, string> = {
  "Go to line": "Vai alla riga", go: "Vai", Find: "Trova", Replace: "Sostituisci", next: "Successivo",
  previous: "Precedente", all: "Tutti", "match case": "Maiuscole/minuscole", "by word": "Parola intera",
  regexp: "Espressione regolare", replace: "Sostituisci", "replace all": "Sostituisci tutti", close: "Chiudi",
  "current match": "corrispondenza attuale", "on line": "alla riga", "replaced $ matches": "sostituite $ corrispondenze",
  "replaced match on line $": "sostituita la corrispondenza alla riga $", "Folded lines": "Righe compresse",
  "Unfolded lines": "Righe espanse", "Fold line": "Comprimi", "Unfold line": "Espandi", to: "a",
  "folded code": "codice compresso", unfold: "espandi",
};

/** CodeMirror's own words for its panels are lowercase («next», «match case»): the bar's labels in sentence case. */
const PHRASES_EN: Record<string, string> = {
  go: "Go", next: "Next", previous: "Previous", all: "All", "match case": "Match case", "by word": "By word",
  regexp: "Regexp", replace: "Replace", "replace all": "Replace all", close: "Close",
};

/** The editor's words in the person's language (⌘F's find bar, ⌘L's go to line, the fold gutter). */
export const phrasesFor = (lang: string): Record<string, string> => (lang === "it" ? PHRASES_IT : PHRASES_EN);

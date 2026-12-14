import { describe, expect, it } from "vitest";
import { languageExtension, languageOf, phrasesFor } from "./languages";

describe("languageOf", () => {
  it("follows today's file-name map", () => {
    expect(languageOf("src/main.py")).toBe("python");
    expect(languageOf("App.TSX")).toBe("typescript");
    expect(languageOf("Gemfile")).toBe("ruby");
    expect(languageOf(".zshrc")).toBe("shell");
    expect(languageOf("Cargo.lock")).toBe("toml");
    expect(languageOf("Info.plist")).toBe("xml");
    expect(languageOf("Makefile")).toBeNull();
    expect(languageOf("notes.txt")).toBeNull();
  });

  it("every language loads", () => {
    for (const name of ["a.js", "a.ts", "a.py", "a.json", "a.html", "a.css", "a.sql", "a.md", "a.c", "a.go", "a.java", "a.xml", "a.rs", "a.yml", "a.swift", "a.sh", "a.toml", "a.rb"]) {
      expect(languageExtension(languageOf(name))).toBeTruthy();
    }
  });
});

// 6c on 5178 (2026-12-06): ⌘F's bar showed CodeMirror's own lowercase words («next», «match case»).
describe("the find bar's words", () => {
  it("are in sentence case in English and Italian", () => {
    const labels = ["next", "previous", "all", "match case", "by word", "regexp", "replace", "replace all", "close"];
    for (const lang of ["en", "it"] as const) {
      const said = phrasesFor(lang);
      for (const l of labels) expect(said[l]?.[0], `${lang}: ${l}`).toMatch(/[A-Z]/);
    }
    expect(phrasesFor("en")["match case"]).toBe("Match case");
    expect(phrasesFor("it")["match case"]).toBe("Maiuscole/minuscole");
    expect(phrasesFor("it").Find).toBe("Trova");
  });
});

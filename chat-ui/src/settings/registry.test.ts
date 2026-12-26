import { describe, expect, it } from "vitest";
import { translate } from "@/i18n/i18n";
import { breadcrumb, fold, lastSection, place, SECTIONS, searchSettings, settingsItem, SETTINGS_INDEX } from "./registry";

// The same cases as today's SettingsCheck.swift (which runs in Italian), in both languages.
const tIt = (s: string) => translate("it", s);
const ids = (q: string, t?: (s: string) => string) => searchSettings(q, t).map((i) => i.id);

describe("settings search", () => {
  it("points directly at the plan, API cards or delegation for the same provider", () => {
    for (const [en, it, id] of [
      ["ChatGPT subscription", "abbonamento ChatGPT", "accounts"],
      ["OpenAI API key", "chiave API OpenAI", "openaiApi"],
      ["Claude API", "API Claude", "anthropicApi"],
      ["Grok API", "chiave Grok", "xaiApi"],
      ["Custom endpoint", "endpoint compatibile", "customEndpoint"],
      ["API budget", "budget API", "cloud"],
      ["Delegate", "delega", "externalAgents"],
      ["Claude Code", "Claude Code", "externalAgents"],
      ["Codex login", "accesso Codex", "externalAgents"],
      ["Grok CLI", "Grok CLI", "externalAgents"],
    ] as const) {
      expect(ids(en)[0], en).toBe(id);
      expect(ids(it, tIt)[0], it).toBe(id);
      expect(place(settingsItem(id), tIt)).toBe("Modelli › Fornitori cloud");
    }
  });

  it("finds rows by their words, in Italian", () => {
    expect(ids("budget", tIt)[0]).toBe("cloud");
    expect(ids("SVEGLIO", tIt)).toEqual(["awake"]);
    expect(ids("diagnostica", tIt)[0]).toBe("export");
    expect(ids("avatar arc", tIt)[0]).toBe("arcKind");
    expect(ids("lingua", tIt)[0]).toBe("language");
    expect(ids("perche", tIt)).toEqual([]);
    expect(ids("   ", tIt)).toEqual([]);
  });

  it("finds rows in English too", () => {
    expect(ids("awake")).toEqual(["awake"]);
    expect(ids("language")[0]).toBe("language");
    expect(ids("terminal level")[0]).toBe("terminalLevel");
  });

  it("ranks a title that starts with the query first, then one that contains it", () => {
    const found = ids("iniziali", tIt);
    expect(found[0]).toBe("initials");
    expect(place(settingsItem("initials"), tIt)).toBe("Generale › Il tuo avatar");
  });

  it("folds case and accents", () => {
    expect(fold("Attività")).toBe("attivita");
    expect(ids("densita", tIt)[0]).toBe("density");
  });

  it("places the footer rows under the sections", () => {
    expect(place(settingsItem("settingsExport"))).toBe("Bottom left, under the sections");
  });
});

describe("settings sections", () => {
  it("keeps today's fifteen sections in order", () => {
    expect(SECTIONS.map((s) => s.id)).toEqual([
      "general", "appearance", "notifications", "shortcuts", "chat", "sessions", "models", "projects",
      "workspace", "security", "connections", "voice", "memory", "diagnostics", "advanced",
    ]);
  });

  it("opens the last section; an older build's providers is Models", () => {
    expect(lastSection("diagnostics")).toBe("diagnostics");
    expect(lastSection("providers")).toBe("models");
    expect(lastSection("nope")).toBe("general");
    expect(lastSection(null)).toBe("general");
  });

  it("says where a page is; a section with one subsection stops at the section", () => {
    expect(breadcrumb("models", 1)).toEqual(["Settings", "Models", "Cloud providers"]);
    expect(breadcrumb("projects", 0)).toEqual(["Settings", "Projects"]);
  });

  it("points every row at a subsection that exists, with a unique id", () => {
    const seen = new Set<string>();
    for (const i of SETTINGS_INDEX) {
      expect(seen.has(i.id), i.id).toBe(false);
      seen.add(i.id);
      expect(SECTIONS.find((s) => s.id === i.section)!.subsections[i.sub], i.id).toBeDefined();
    }
  });
});

it("keeps local files on the Mac and opens both discovery results under Hugging Face without moving legacy links", () => {
  const section = SECTIONS.find((s) => s.id === "models")!;
  expect(section.menuOrder?.map((i) => section.subsections[i])).toEqual(["On the Mac", "Hugging Face", "Cloud providers", "Subagents", "Fallback"]);
  for (const id of ["popularModels", "modelSearch"]) {
    const row = settingsItem(id)!;
    expect(breadcrumb(row.section, row.sub)).toEqual(["Settings", "Models", "Hugging Face"]);
  }
  expect(settingsItem("addModelFile")?.sub).toBe(0);
  expect(ids("classifica", tIt)).toContain("popularModels");
});

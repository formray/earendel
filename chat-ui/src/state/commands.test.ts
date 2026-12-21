import { describe, expect, it } from "vitest";
import { ageOn, contextUsage, fillTags, formatTokens, matchingCommands, matchingPrompts, promptFields, replaceTrigger, replaceVariables, triggerQuery, type TagContext } from "./commands";

describe("the trigger word the caret is in (today's suggestion: line start or after a space)", () => {
  it("finds «/», «#» and «$» words, not the same signs inside a word", () => {
    expect(triggerQuery("/sum", 4)).toEqual({ char: "/", start: 0, q: "sum" });
    expect(triggerQuery("see #doc", 8)).toEqual({ char: "#", start: 4, q: "doc" });
    expect(triggerQuery("use $", 5)).toEqual({ char: "$", start: 4, q: "" });
    expect(triggerQuery("a/b C# x$y", 10)).toBeNull();
    expect(triggerQuery("/sum more", 9)).toBeNull();
  });

  it("replaces the word and puts the caret after what was inserted", () => {
    const t = triggerQuery("hi /sum!", 7)!;
    expect(replaceTrigger("hi /sum!", t, "Summarise")).toEqual({ text: "hi Summarise!", caret: 12 });
  });

  it("offers Model and Settings on their start, as today", () => {
    expect(matchingCommands("")).toEqual(["model", "settings"]);
    expect(matchingCommands("SE")).toEqual(["settings"]);
    expect(matchingCommands("x")).toEqual([]);
  });

  it("offers the Prompts whose command contains the letters, by name (today's filteredPrompts)", () => {
    const p = (command: string, name: string) => ({ command, name, content: "" });
    expect(matchingPrompts([p("summary", "Zeta"), p("sum", "Alpha"), p("draft", "Beta")], "SUM").map((x) => x.command)).toEqual(["sum", "summary"]);
    expect(matchingPrompts([p("draft", "Beta")], "aft")).toHaveLength(1);
  });

  it("adds Fork and Status where the chat allows them, first, as today", () => {
    expect(matchingCommands("", { fork: true, status: true })).toEqual(["fork", "status", "model", "settings"]);
    expect(matchingCommands("s", { fork: false, status: true })).toEqual(["status", "settings"]);
  });
});

describe("Status's context usage (today's getLocalContextUsage, compaction off)", () => {
  it("is the last counted answer plus an estimate of what follows, else an estimate of the whole branch", () => {
    const q = { text: "x".repeat(40) };
    expect(contextUsage([q, { text: "ok", usage: { prompt_tokens: 100, completion_tokens: 20 } }, q])).toBe(120 + 4 + 10);
    expect(contextUsage([q, q])).toBe(2 * (4 + 10));
    expect(contextUsage([])).toBeNull();
  });

  it("writes the count as today: 950, 1.2k, 12k, 1.5m", () => {
    expect([950, 1230, 12_400, 1_500_000].map(formatTokens)).toEqual(["950", "1.2k", "12k", "1.5m"]);
  });
});

describe("a prompt's {{variables}} (today's extractInputVariables)", () => {
  it("reads typed definitions with their properties, then plain ones, each key once", () => {
    const f = promptFields('Write to {{who | select:options=["Ada","Bob"]:required}} about {{topic}} in {{words | number:min=10:max="200":default=50}}, {{topic}}.');
    expect(f).toEqual([
      { key: "who", type: "select", required: true, options: ["Ada", "Bob"] },
      { key: "words", type: "number", required: false, min: "10", max: "200", default: "50" },
      { key: "topic", type: "text", required: false },
    ]);
  });

  it("puts the values in, leaving a key without one as it is", () => {
    expect(replaceVariables("To {{who | select:options=[\"A\"]}}, {{topic}}; {{other}}.", { who: "Ada", topic: "tea" })).toBe("To Ada, tea; {{other}}.");
  });
});

describe("a prompt's tags (today's textVariableHandler)", () => {
  const ctx = (over: Partial<TagContext> = {}): TagContext => ({
    now: new Date(2026, 11, 4, 9, 5, 7),
    language: "en-US",
    person: {},
    clipboard: () => Promise.resolve("one\r\ntwo"),
    location: () => Promise.resolve(null),
    ...over,
  });

  it("fills the clock, the language and the clipboard (CRLF as LF)", async () => {
    const r = await fillTags("{{CURRENT_DATE}} {{CURRENT_TIME}} {{CURRENT_WEEKDAY}} {{USER_LANGUAGE}} [{{CLIPBOARD}}]", ctx());
    expect(r.text).toBe("2026-12-04 09:05:07 Friday en-US [one\ntwo]");
    expect(r.failed).toEqual([]);
  });

  it("names the person «User» when the name is empty; leaves empty fields as tags; age from the birth date", async () => {
    expect((await fillTags("{{USER_NAME}} {{USER_EMAIL}} {{USER_AGE}}", ctx())).text).toBe("User {{USER_EMAIL}} {{USER_AGE}}");
    const r = await fillTags("{{USER_NAME}} {{USER_EMAIL}} {{USER_AGE}} {{USER_BIRTH_DATE}}", ctx({ person: { name: "Ada", email: "ada@example.com", birth_date: "1990-12-05" } }));
    expect(r.text).toBe("Ada ada@example.com 35 1990-12-05");
    expect(ageOn("1990-12-04", new Date(2026, 11, 4))).toBe("36");
  });

  it("says what could not be read: an unreadable clipboard stays a tag, a refused place is LOCATION_UNKNOWN", async () => {
    const r = await fillTags("{{CLIPBOARD}} {{USER_LOCATION}}", ctx({ clipboard: () => Promise.reject(new Error("denied")) }));
    expect(r.text).toBe("{{CLIPBOARD}} LOCATION_UNKNOWN");
    expect(r.failed).toEqual(["clipboard", "location"]);
  });
});

it("counts the cached prefix once even when the last prompt read only its new suffix", () => {
  const usage = { prompt_tokens: 64, cached_tokens: 12250, completion_tokens: 258 };
  expect(contextUsage([{ text: "earlier" }, { text: "ok", usage }])).toBe(12572);
});

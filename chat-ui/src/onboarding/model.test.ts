import { describe, expect, it } from "vitest";
import { it as italian } from "@/i18n/it";
import { answersText, back, cleanGreeting, edit, emptyAnswers, fixedGreeting, next, ONBOARDING_DATA_STRINGS, progress, shownSteps, start, type Answers } from "./model";

const accents = [{ id: "earendel", name: "Earendel" }, { id: "sage", name: "Sage" }];
const with_ = (a: Partial<Answers>): Answers => ({ ...emptyAnswers(), ...a });

describe("steps", () => {
  it("asks for voice only when the voice package is there", () => {
    expect(shownSteps(true)).toEqual(["name", "accent", "theme", "layout", "apps", "language", "about", "folder", "voice", "summary"]);
    expect(shownSteps(false)).not.toContain("voice");
  });
});

describe("the walk", () => {
  it("waits for a name, then moves on; Back goes one step back", () => {
    let f = start(false, emptyAnswers());
    expect(next(f)).toBe(f);
    f = next({ ...f, answers: with_({ name: "Beppe" }) });
    expect(f.steps[f.index]).toBe("accent");
    expect(back(f).steps[back(f).index]).toBe("name");
    expect(progress(f)).toEqual([2, 8]);
  });

  it("Edit opens a step from the summary; Continue returns to the summary keeping the change", () => {
    let f = start(true, with_({ name: "Beppe", about: "Apps" }));
    while (f.steps[f.index] !== "summary") f = next(f);
    expect(progress(f)).toEqual([9, 9]);
    f = edit(f, "about");
    expect(f.steps[f.index]).toBe("about");
    f = next({ ...f, answers: { ...f.answers, about: "Other" } });
    expect(f.steps[f.index]).toBe("summary");
    expect(f.answers.about).toBe("Other");
  });

  it("Back during an Edit returns to the summary with the answer as it was", () => {
    let f = start(true, with_({ name: "Beppe", voice: true }));
    while (f.steps[f.index] !== "summary") f = next(f);
    f = edit(f, "voice");
    f = back({ ...f, answers: { ...f.answers, voice: false } });
    expect(f.steps[f.index]).toBe("summary");
    expect(f.answers.voice).toBe(true);
    expect(f.steps[back(f).index]).toBe("voice");
  });
});

describe("the summary", () => {
  it("words each answer, empty ones included", () => {
    const a = with_({ name: "Giuseppe", callName: "Beppe", accent: "sage", theme: "dark", layout: "focus", connected: ["GitHub"], language: "en", about: "  I build\napps ", folder: "/Users/me/Code", voice: true });
    expect(answersText("en", a, "name", accents, "/Users/me")).toBe("Giuseppe, Beppe to Arc");
    expect(answersText("en", a, "accent", accents, "/Users/me")).toBe("Sage");
    expect(answersText("en", a, "theme", accents, "/Users/me")).toBe("Dark");
    expect(answersText("en", a, "layout", accents, "/Users/me")).toBe("Focus");
    expect(answersText("en", a, "apps", accents, "/Users/me")).toBe("GitHub");
    expect(answersText("en", a, "language", accents, "/Users/me")).toBe("English");
    expect(answersText("en", a, "about", accents, "/Users/me")).toBe("I build apps");
    expect(answersText("en", a, "folder", accents, "/Users/me")).toBe("~/Code");
    expect(answersText("en", a, "voice", accents, "/Users/me")).toBe("Yes, reading aloud and dictation");
    const none = emptyAnswers();
    expect(["name", "apps", "folder", "voice"].map((s) => answersText("en", none, s as never, accents, "/Users/me"))).toEqual(["Not given", "None for now", "Not given", "Not chosen"]);
    expect(answersText("it", a, "name", accents, "/Users/me")).toBe("Giuseppe, per Arc Beppe");
  });
});

describe("the greeting", () => {
  it("is the fixed line in the answer's language when no model answers", () => {
    expect(fixedGreeting(with_({ name: "Giuseppe", callName: "Beppe", language: "en" }))).toBe("Nice to meet you, Beppe. I'm ready when you are.");
    expect(fixedGreeting(with_({ language: "it" }))).toBe("Piacere di conoscerti. Quando vuoi, sono qui.");
  });
  it("keeps a model's reply only as one short clean line", () => {
    expect(cleanGreeting("<think>hm</think>\n\n“Welcome, Beppe!”\nMore")).toBe("Welcome, Beppe!");
    expect(cleanGreeting("Hi")).toBeNull();
    expect(cleanGreeting("x".repeat(161))).toBeNull();
    expect(cleanGreeting("<b>Hi there</b>")).toBeNull();
  });
});

describe("Italian", () => {
  it("every string the presentation keeps as data has an Italian translation", () => {
    expect(ONBOARDING_DATA_STRINGS.filter((s) => !(s in italian))).toEqual([]);
  });
});

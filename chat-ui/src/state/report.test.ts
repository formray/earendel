import { describe, expect, it } from "vitest";
import { deliveredThreeJsGame as real } from "@/ui/fixtures/deliveredThreeJsGame";
import { splitReport } from "./report";

describe("a delivery's summary read as 0.5's report: result, Arc's account, the host's facts", () => {
  it("Giuseppe's three.js delivery: the first sentence on top, the host's two notes as facts", () => {
    const r = splitReport(real.delivery!.summary);
    expect(r.result).toBe(
      "NEON HORIZON — piccolo gioco three.js con estetica vaporwave: sei una nave wireframe su una griglia al neon che scorre verso un sole a fasce tra magenta e giallo, con piramidi wireframe ai lati, stelle, nebbia viola e bloom per il glow.",
    );
    expect(r.facts).toHaveLength(2);
    expect(r.facts[0]).toMatch(/^some commands ran in the Mac's open terminal/);
    expect(r.facts[1]).toMatch(/^Cosa Arc non ha eseguito: /);
    expect(r.account.startsWith(r.result)).toBe(true);
    expect(r.account).toContain("aperto nel browser con `open http://127.0.0.1:8123`.");
    expect(r.account).not.toContain("Cosa Arc non ha eseguito");
  });

  it("never ends the result inside a code span, a link or a web address", () => {
    const run = "Run `make test. all` first, then open the page it prints in the Browser panel.";
    expect(splitReport(`${run} Then rest.`).result).toBe(run);
    const see = "See [the v1. docs](https://x.io/a. b) for every option the command line takes.";
    expect(splitReport(`${see} Then rest.`).result).toBe(see);
    const open = "Open http://127.0.0.1:8123/a.html? It works as a page in the Browser panel.";
    expect(splitReport(`${open} Later.`).result).toBe(open);
  });

  it("a short first sentence takes the second with it; never a third", () => {
    expect(splitReport("Done. The site has three pages and a contact form. Tests pass.").result).toBe("Done. The site has three pages and a contact form.");
  });

  it("a text with no sentence end is the result as a whole", () => {
    const r = splitReport("wordfreq counts words");
    expect(r.result).toBe("wordfreq counts words");
    expect(r.account).toBe("wordfreq counts words");
    expect(r.facts).toEqual([]);
  });

  it("notes only: no result, only facts", () => {
    expect(splitReport("- Port 8080\n- Tests pass")).toEqual({ result: "", account: "", facts: ["Port 8080", "Tests pass"] });
  });

  it("a list inside the model's paragraph stays Arc's account", () => {
    const r = splitReport("Made the CLI.\nFiles:\n- main.py\n- test_main.py");
    expect(r.facts).toEqual([]);
    expect(r.account).toContain("- test_main.py");
  });
});

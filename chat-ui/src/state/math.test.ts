import { describe, expect, it } from "vitest";
import { dollarMath } from "./math";

describe("dollarMath", () => {
  it("turns $x$ into inline math", () => {
    expect(dollarMath("the first $n$ even numbers, $a^2 + b^2$")).toBe("the first $$n$$ even numbers, $$a^2 + b^2$$");
  });

  it("leaves prices alone", () => {
    expect(dollarMath("costs $5 and $10 today")).toBe("costs $5 and $10 today");
    expect(dollarMath("from $5 to $10, or $20.")).toBe("from $5 to $10, or $20.");
    expect(dollarMath("$ 3 $")).toBe("$ 3 $");
  });

  it("leaves display math, escaped dollars and code alone", () => {
    expect(dollarMath("$$x$$ and \\$5$")).toBe("$$x$$ and \\$5$");
    expect(dollarMath("`echo $HOME$PATH` and $x$")).toBe("`echo $HOME$PATH` and $$x$$");
    expect(dollarMath("```sh\necho $a$\n```\n$b$")).toBe("```sh\necho $a$\n```\n$$b$$");
  });
});

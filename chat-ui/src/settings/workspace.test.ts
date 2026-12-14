import { describe, expect, it } from "vitest";
import { parseEnv } from "./workspace";

describe("terminal variables", () => {
  it("keeps NAME=value lines, skips blanks and comments", () => {
    expect(parseEnv("FOO=1\n\n# note\nBAR = two=2 ")).toEqual({ env: { FOO: "1", BAR: " two=2" }, problems: [] });
  });

  it("refuses each bad line with its reason", () => {
    const { env, problems } = parseEnv("PATH=/x\nEARENDEL_X=1\nDYLD_INSERT_LIBRARIES=a\nEDITOR=vim\nGITHUB_TOKEN=abc\n9X=1\nnoequals");
    expect(env).toEqual({});
    expect(problems.map((p) => p.text)).toEqual([
      "{name} is set by Earendel.",
      "{name} is set by Earendel.",
      "{name} makes the shell run programs: set it in your .zshrc if you need it.",
      "{name} makes the shell run programs: set it in your .zshrc if you need it.",
      "{name} looks like a secret: keys are not saved here.",
      "“{name}” is not a variable name.",
      "“{line}”: = is missing.",
    ]);
  });
});

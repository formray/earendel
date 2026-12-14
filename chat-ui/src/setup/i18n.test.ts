import { describe, expect, it } from "vitest";
import { it as italian } from "@/i18n/it";
import { SETUP_MODEL_STRINGS } from "./model";
import { MOTION_STRINGS } from "./motion";
import { SETUP_SCREEN_STRINGS } from "./screen";

/** Words the setup screen holds as data (passed to translate() through a variable, so the shared scan cannot see them). */
const DATA_STRINGS = [...SETUP_MODEL_STRINGS, ...SETUP_SCREEN_STRINGS, ...MOTION_STRINGS];

describe("setup i18n", () => {
  it("every word the setup screen keeps as data has an Italian translation", () => {
    expect(DATA_STRINGS.filter((s) => !(s in italian))).toEqual([]);
  });
});

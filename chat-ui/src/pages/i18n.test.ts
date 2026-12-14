import { describe, expect, it } from "vitest";
import { it as italian } from "@/i18n/it";
import { HELP_SECTIONS, SHORTCUTS } from "./help/HelpPage";
import { ACTIVITY_DATA_STRINGS } from "./activity/model";
import { STEP_DATA_STRINGS } from "./activity/steps";
import { ARTIFACT_DATA_STRINGS } from "./artifacts/model";
import { MEMORY_DATA_STRINGS } from "./memory/texts";
import { ROUTINE_DATA_STRINGS } from "./routines/model";
import { PLACE_LABELS } from "./PlaceRows";

/** Strings the pages hold as data (passed to t() through a variable, so the shared scan cannot see them). */
const DATA_STRINGS = [...HELP_SECTIONS.flatMap((s) => [s.title, s.text]), ...SHORTCUTS.map((s) => s.action), ...MEMORY_DATA_STRINGS, ...ARTIFACT_DATA_STRINGS, ...ROUTINE_DATA_STRINGS, ...ACTIVITY_DATA_STRINGS, ...STEP_DATA_STRINGS, ...PLACE_LABELS];

describe("pages i18n", () => {
  it("every string the pages keep as data has an Italian translation", () => {
    expect(DATA_STRINGS.filter((s) => !(s in italian))).toEqual([]);
  });
});

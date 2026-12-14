import { describe, expect, it } from "vitest";
import settings from "./settings/SettingsWindow.tsx?raw";
import modelLibrary from "./settings/ModelLibrary.tsx?raw";
import findModels from "./settings/FindModels.tsx?raw";
import shortcuts from "./settings/pages/Shortcuts.tsx?raw";
import searchDialog from "./ui/SearchDialog.tsx?raw";
import files from "./workspace/files/FilesPanel.tsx?raw";
import changes from "./workspace/changes/ChangesPanel.tsx?raw";
import artifacts from "./pages/artifacts/ArtifactsPage.tsx?raw";

/** The `<input …>` (up to its closing `/>`) whose aria-label is `label`. */
function inputLabelled(source: string, label: string): string {
  const at = source.indexOf(`aria-label={t("${label}")}`);
  expect(at, label).toBeGreaterThan(-1);
  const start = source.lastIndexOf("<input", at);
  return source.slice(start, source.indexOf("/>", at));
}

describe("the chat's search and filter fields", () => {
  it("take the text as typed: no autocorrect, autocapitalisation, spelling or completion", () => {
    // rc.12: macOS's corrections in the web view turned «renderer» into «Renderer» in a search field.
    const fields: [string, string][] = [
      [settings, "Search settings"],
      [modelLibrary, "Find a model"],
      [findModels, "Search Hugging Face"],
      [shortcuts, "Search for a shortcut"],
      [searchDialog, "Search chats"],
      [files, "Filter the project files"],
      [changes, "Search the changed files"],
      [artifacts, "Search artifacts…"],
    ];
    const missing = fields.flatMap(([source, label]) => {
      const input = inputLabelled(source, label);
      return ['autoComplete="off"', 'autoCorrect="off"', 'autoCapitalize="off"', "spellCheck={false}"].filter((a) => !input.includes(a)).map((a) => `${label}: ${a}`);
    });
    expect(missing).toEqual([]);
  });
});

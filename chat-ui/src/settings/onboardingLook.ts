import type { Theme as Appearance } from "@/onboarding/model";
import { translate } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { applyLayout, currentLayout, type Layout } from "./layout";
import { ACCENTS, hex, resolveAccent, type Accent, type PresetAccent, type Theme } from "./look";
import { pref, save, setPref, usePrefs } from "./prefs";
import { saveSettings } from "./v1";

/** What the presentation picks: a colour, light or dark (v1 `appearance`), a window layout. */
export type PresentedLook = { accent: string; theme: Appearance; layout: Layout };

/** v1 `appearance` as the presentation knows it; anything else is «system». */
const appearanceOf = (a: string | undefined): Appearance => (a === "light" || a === "dark" ? a : "system");

const isAccent = (id: string): id is Accent => id === "custom" || Object.hasOwn(ACCENTS, id);

function dark(appearance: Appearance): boolean {
  return appearance === "dark" || (appearance === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
}

/**
 * The look port of 6d's presentation (onboarding/bind.ts `LookPort`): the colour and layout are this
 * window's preferences, light or dark is the host's `appearance`. A preview shows a choice at once and
 * tells the host nothing; Skip puts back what was there when the presentation opened.
 */
export function lookPort() {
  const settings = () => useStore.getState().settings;
  const lang = settings()?.language === "it" ? "it" : "en";
  const appearance = appearanceOf(settings()?.appearance);
  const theme = pref("EarendelTheme") as Theme;
  const accents = (Object.keys(ACCENTS) as PresetAccent[]).map((id) => ({
    id: id as string,
    name: translate(lang, ACCENTS[id].name),
    color: hex(resolveAccent(theme, id, dark(appearance)).accent),
  }));
  if (pref("EarendelAccent") === "custom") {
    accents.push({
      id: "custom",
      name: translate(lang, "Custom"),
      color: hex(resolveAccent(theme, "custom", dark(appearance), pref("EarendelCustomAccent")).accent),
    });
  }
  let saved = { prefs: usePrefs.getState().values, appearance };
  const show = (a: Appearance) => {
    const now = settings();
    if (now) useStore.setState({ settings: { ...now, appearance: a } });
  };
  return {
    accents,
    current: (): PresentedLook => ({ accent: pref("EarendelAccent"), theme: appearanceOf(settings()?.appearance), layout: currentLayout() ?? "simple" }),
    preview: (look: PresentedLook) => {
      if (isAccent(look.accent)) setPref("EarendelAccent", look.accent);
      applyLayout(look.layout);
      show(look.theme);
    },
    restore: () => {
      save(saved.prefs);
      show(saved.appearance);
    },
    save: async (look: PresentedLook) => {
      if (isAccent(look.accent)) setPref("EarendelAccent", look.accent);
      applyLayout(look.layout);
      show(saved.appearance);
      await saveSettings({ appearance: look.theme });
      saved = { prefs: usePrefs.getState().values, appearance: appearanceOf(settings()?.appearance ?? look.theme) };
    },
  };
}

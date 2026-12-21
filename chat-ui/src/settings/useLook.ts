import { useEffect, useState } from "react";
import { useStore } from "@/state/store";
import { lookVars, setBrandAccent, type Look } from "./look";

// The brand accent candidates in the preview (look.ts BRAND_ACCENTS): `?accent=amber|ice|phosphor|today`, kept on this page.
const PREVIEW_KEY = "EarendelAccentPreview";
try {
  const asked = new URLSearchParams(location.search).get("accent");
  if (asked) localStorage.setItem(PREVIEW_KEY, asked);
  setBrandAccent(localStorage.getItem(PREVIEW_KEY));
} catch {
  // No storage (a test, a locked page): the recommended accent.
}
import { usePref } from "./prefs";

/** Light or dark as v1's `appearance` and the Mac say. */
export function useDark(): boolean {
  const appearance = useStore((s) => s.settings?.appearance ?? "system");
  const [mac, setMac] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const m = matchMedia("(prefers-color-scheme: dark)");
    const on = () => setMac(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return appearance === "dark" || (appearance === "system" && mac);
}

/** The look the person chose in Settings › Appearance. */
export function useLookChoice(): Look {
  return {
    theme: usePref("EarendelTheme") as Look["theme"],
    accent: usePref("EarendelAccent") as Look["accent"],
    customAccent: usePref("EarendelCustomAccent"),
    highContrast: usePref("EarendelHighContrast"),
    font: usePref("EarendelInterfaceFont") as Look["font"],
    scale: usePref("EarendelInterfaceScale"),
    chatText: usePref("EarendelChatTextSize"),
    lineSpacing: usePref("EarendelLineSpacing") as Look["lineSpacing"],
    codeFont: usePref("EarendelCodeFont") as Look["codeFont"],
    codeSize: usePref("EarendelCodeSize"),
  };
}

/** Applies the look to <html>: colors, type, density and reduced motion. Called once by the app. */
export function useLook() {
  const dark = useDark();
  const look = useLookChoice();
  const density = usePref("EarendelDensity");
  const still = usePref("EarendelReduceMotion");
  const key = JSON.stringify(look);
  useEffect(() => {
    const root = document.documentElement;
    const choice = JSON.parse(key) as Look;
    root.dataset.theme = dark ? "dark" : "light";
    root.dataset.palette = choice.theme;
    root.dataset.highContrast = String(choice.highContrast);
    for (const [k, v] of Object.entries(lookVars(choice, dark))) root.style.setProperty(k, v);
    root.dataset.density = density;
    root.dataset.reduceMotion = String(still);
  }, [dark, key, density, still]);
}

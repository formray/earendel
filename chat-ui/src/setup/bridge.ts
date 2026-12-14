import { useSyncExternalStore } from "react";
import type { Lang } from "@/i18n/i18n";

/**
 * The first-start screen's route: the shell opens the page at `#/setup` while setup-runner works and
 * hands it each line through `window.earendel.setup` (`onSetup`, shell/bridge.d.ts); on ready it opens
 * the host's page. The screen talks to no host: there is none yet.
 */
const SETUP_HASH = /^#\/setup\/?$/;

const subscribe = (cb: () => void) => {
  window.addEventListener("hashchange", cb);
  return () => window.removeEventListener("hashchange", cb);
};

/** Whether the shell shows the first-start screen. */
export const useSetupRoute = () => useSyncExternalStore(subscribe, () => SETUP_HASH.test(location.hash));

/** The screen's language before any host answers: the Mac's first Italian or English (L10n.swift), else English. */
export function setupLang(languages: readonly string[]): Lang {
  for (const l of languages) {
    const code = l.slice(0, 2).toLowerCase();
    if (code === "it" || code === "en") return code;
  }
  return "en";
}

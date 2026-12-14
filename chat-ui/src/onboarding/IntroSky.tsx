import { useSyncExternalStore } from "react";
import { usePref } from "@/settings/prefs";
import { Backdrop } from "@/setup/Backdrop";
import { SETUP_VARS } from "@/setup/palette";
import { Starfield } from "./Starfield";

const root = () => document.documentElement;
function subscribe(change: () => void) {
  const watch = new MutationObserver(change);
  watch.observe(root(), { attributes: true, attributeFilter: ["data-theme"] });
  return () => watch.disconnect();
}
const dark = () => root().dataset.theme === "dark";

/**
 * The sky behind Arc's introduction. In the dark theme it is the first-start screen's own nebula and
 * stars (setup/Backdrop, the approved shader), so the introduction follows the loading screen without a
 * seam. The light theme keeps the soft drifting stars, since the nebula is a night sky and would darken
 * the page behind dark text. It follows the theme as the person previews one.
 */
export function IntroSky() {
  const night = useSyncExternalStore(subscribe, dark, () => false);
  const reduce = usePref("EarendelReduceMotion");
  const still = reduce || !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  if (!night) return <Starfield />;
  return (
    <div style={SETUP_VARS} data-sky="nebulosa">
      <Backdrop sky="nebulosa" running={!still} fade={false} reduced={still} onRenderer={() => {}} />
    </div>
  );
}

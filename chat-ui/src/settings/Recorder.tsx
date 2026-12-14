import { useEffect, useState } from "react";
import { useT } from "@/i18n/i18n";
import { cx } from "@/kit";
import { shellCall } from "./shell";
import { fromEvent, keycaps, type Combo } from "./shortcuts";

/** A key combination: click, then press the new one; Esc keeps the one before (today's recorder). While it
 *  listens the shell's menus have no keys (C.2); the key it takes is stopped here, so no menu runs it after. */
export function Recorder({ combo, label, onPick }: { combo: Combo | null; label: string; onPick: (c: Combo) => void }) {
  const t = useT();
  const [listening, setListening] = useState(false);
  useEffect(() => {
    if (!listening) return;
    const recording = shellCall("recordingShortcut");
    void recording?.(true);
    return () => void recording?.(false);
  }, [listening]);
  return (
    <button
      type="button"
      aria-label={label}
      data-recording={listening || undefined}
      onClick={(e) => {
        // WebKit on macOS does not focus a clicked button; the keys must arrive here.
        e.currentTarget.focus();
        setListening(true);
      }}
      onBlur={() => setListening(false)}
      onKeyDown={(e) => {
        if (!listening) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") return setListening(false);
        const c = fromEvent(e.nativeEvent);
        if (!c) return;
        setListening(false);
        onPick(c);
      }}
      className={cx("inline-flex min-w-24 items-center justify-center gap-0.5 rounded-md border px-2 py-1 text-[12.5px] focus-visible:outline-2 focus-visible:outline-accent", listening ? "border-accent bg-accent-soft text-accent" : "border-edge bg-raised")}
    >
      {listening ? t("Press the keys…") : combo ? keycaps(combo).map((k, i) => <kbd key={i} className="rounded bg-panel px-1 font-sans">{k}</kbd>) : <span className="text-faint">{t("None")}</span>}
    </button>
  );
}

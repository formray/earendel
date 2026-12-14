import { useEffect, useRef, useState } from "react";
import { translate } from "@/i18n/i18n";
import { onSetup, shell } from "@/frame/shell";
import { cx } from "@/kit";
import { wordDelay, words } from "@/onboarding/stage";
import { setPref, usePref } from "@/settings/prefs";
import { Backdrop } from "./Backdrop";
import { setupColour, SETUP_VARS } from "./palette";
import { setupLang } from "./bridge";
import { crossfades, reduced, running, SKIES, stillMotion, type Motion, type Sky } from "./motion";
import { failed, receive, reset, shown, type Screen } from "./screen";
import type { StepState } from "./model";

const QUIET = "min-h-10 rounded-md border border-(--setup-line) bg-(--setup-panel) px-[13px] text-[12px] hover:bg-(--setup-hover) disabled:opacity-50";
const FOCUS = "focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-(--setup-focus)";

/**
 * The first-start screen (SetupView.swift, design EAR-131-UX01): Earendel's identity, five steps, the
 * download with bytes, speed and time left, errors with Try again and the report, the technical lines,
 * and at the bottom the background switch. It runs before any host exists:
 * the shell feeds it the runner's lines through `onSetup` and acts through `shell()`.
 */
export function SetupScreen({ languages = navigator.languages }: { languages?: readonly string[] }) {
  const [lang] = useState(() => setupLang(languages));
  const t = (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
  const [screen, setScreen] = useState<Screen>(() => reset(lang));
  // Today's EarendelSetupSky: this window's preference, the host's too once its `/preferences` carries it.
  const sky = usePref("EarendelSetupSky");
  const [motion, setMotion] = useState<Motion>(() =>
    stillMotion({
      systemReduced: matchMedia("(prefers-reduced-motion: reduce)").matches,
      visible: !document.hidden,
    }),
  );
  const [details, setDetails] = useState(false);
  const retry = useRef<HTMLButtonElement>(null);

  useEffect(() => onSetup((line) => setScreen((s) => receive(s, line, Date.now() / 1000))), []);
  useEffect(() => {
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const system = () => setMotion((m) => ({ ...m, systemReduced: media.matches }));
    const visibility = () => setMotion((m) => ({ ...m, visible: !document.hidden }));
    media.addEventListener("change", system);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      media.removeEventListener("change", system);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, []);

  const v = shown(screen);
  // Return presses Try again (SetupView's key equivalent): it takes the focus when it appears.
  useEffect(() => {
    if (v.retry) retry.current?.focus();
  }, [v.retry]);

  const choose = (next: Sky) => setPref("EarendelSetupSky", next);
  const report = screen.report;
  const canReveal = !!report && !!shell();
  // A new run starts from the first step: what is downloaded stays on the Mac, and the runner says so again.
  const tryAgain = () => {
    const bridge = shell();
    if (!bridge) return;
    setScreen(reset(lang));
    void bridge.retrySetup().catch(() => setScreen(failed));
  };
  const revealReport = (path: string) => void shell()?.revealInFinder(path).catch(() => undefined);
  const canEnter = v.enter && !!shell()?.enterNow;
  const enterNow = () => void shell()?.enterNow().catch(() => undefined);

  return (
    // The setup window only moves (founder, 2026-12-07): any empty part of the page drags it; buttons, fields
    // and labels stay controls (Tauri's "deep" drag region), and the details text stays selectable.
    <div data-tauri-drag-region="deep" style={SETUP_VARS} className="h-full overflow-y-auto text-(--setup-ink) antialiased [color-scheme:dark]">
      <div className="relative flex min-h-full flex-col">
        <Backdrop sky={sky} running={running(motion)} fade={crossfades(motion, true)} reduced={reduced(motion)} onRenderer={(renderer) => setMotion((m) => ({ ...m, renderer }))} />
        <main className="mx-auto w-full max-w-[1140px] px-12 pt-[clamp(58px,9.5vh,120px)] pb-[35px] max-[850px]:px-[30px]">
          <div className="flex items-center gap-[13px]">
            <BrandSymbol />
            <span className="text-[32px] font-medium tracking-[-1.3px] text-(--setup-title)">earendel</span>
          </div>
          <p className="mt-[14px] text-[14px] text-(--setup-tagline)">{t("Your AI space, on this Mac.")}</p>

          <div className="mt-[60px] grid grid-cols-[190px_1fr] gap-x-[45px] max-[850px]:grid-cols-[155px_1fr] max-[850px]:gap-x-[25px] max-[560px]:block">
            <ol aria-label={t("Setup steps")} className="grid content-start gap-[29px] max-[560px]:mb-8">
              {v.steps.map((s) => (
                <li
                  key={s.id}
                  aria-label={s.label}
                  aria-current={s.state === "active" ? "step" : undefined}
                  className={cx("flex items-center gap-[14px] text-[15px] font-medium whitespace-nowrap", STEP_INK[s.state])}
                >
                  <StepMark state={s.state} />
                  {s.title}
                </li>
              ))}
            </ol>

            <section aria-label={t("Setup")} aria-live="polite" className="min-w-0">
              {/* Fixed rows (founder, 2026-12-10): the headline keeps two lines and the download its row, so
                  a longer step never moves what is below; each new step's words arrive as in the welcome. */}
              <p key={`e-${v.eyebrow}`} className={cx("setup-rise mb-[22px] text-[12px] font-semibold tracking-[.1em]", v.failed ? "text-(--setup-failure)" : "text-(--setup-ice)")}>{v.eyebrow}</p>
              <h1 data-setup-row="headline" className={cx("mb-5 min-h-[2.4em] text-[clamp(26px,3vw,36px)] leading-[1.2] font-semibold tracking-[-1.1px]", v.failed ? "text-(--setup-failure)" : "text-(--setup-title)")}>
                <Words key={v.headline} text={v.headline} />
              </h1>
              <div data-setup-row="progress" className="min-h-[138px]">
              {v.amount && <p className="setup-rise text-[17px] text-(--setup-amount) tabular-nums [overflow-wrap:anywhere]">{v.amount}</p>}
              {v.meter && (
                <div>
                  <div className="mt-[25px] mb-3 flex justify-between gap-4 text-[14px] text-(--setup-ice) tabular-nums">
                    <span>{v.meter.percent}</span>
                    <span className="text-[12px] text-(--setup-pace)">{v.meter.pace}</span>
                  </div>
                  <div
                    role="progressbar"
                    aria-label={v.meter.label}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={Math.floor(v.meter.fraction * 100)}
                    aria-valuetext={v.meter.value || undefined}
                    className="h-[5px] overflow-hidden rounded-[2.5px] bg-(--setup-track)"
                  >
                    <div
                      className="h-full rounded-[2.5px]"
                      style={{
                        width: `${v.meter.fraction * 100}%`,
                        background: setupColour("ice"),
                      }}
                    />
                  </div>
                </div>
              )}
              <p className="mt-[17px] text-[13px] text-(--setup-muted) tabular-nums">{v.time}</p>
              </div>
              <p key={`h-${v.hint}`} data-setup-row="hint" className="setup-rise mt-[22px] mb-4 min-h-[3.4em] max-w-[520px] text-[13px] leading-[1.7] text-(--setup-muted)">{v.hint}</p>
              {(v.retry || canReveal || canEnter) && (
                <div className="mb-3 flex gap-2.5">
                  {canEnter && (
                    <button type="button" onClick={enterNow} title={t("Open Earendel now: the download goes on, and Arc answers as soon as Arc Light is here.")} className={cx(QUIET, FOCUS, "border-(--setup-ice-line) text-(--setup-ice-bright)")}>
                      {t("Enter now")}
                    </button>
                  )}
                  {v.retry && (
                    <button ref={retry} type="button" onClick={tryAgain} className={cx(QUIET, FOCUS, "border-(--setup-ice-line) text-(--setup-ice-bright)")}>
                      {t("Try again")}
                    </button>
                  )}
                  {canReveal && (
                    <button type="button" onClick={() => revealReport(report.path)} className={cx(QUIET, FOCUS)}>
                      {t("Show report")}
                    </button>
                  )}
                </div>
              )}
              <button type="button" aria-expanded={details} onClick={() => setDetails((d) => !d)} className={cx("min-h-9 text-[13px] text-(--setup-detail) underline underline-offset-2", FOCUS)}>
                {details ? t("Hide details") : t("Technical details")}
              </button>
              {details && (
                <pre data-tauri-drag-region="false" className="mt-2 h-[140px] overflow-y-auto border border-(--setup-line) bg-(--setup-well) p-3 font-mono text-[11px] leading-[1.65] whitespace-pre-wrap text-(--setup-detail) [overflow-wrap:anywhere]">
                  {screen.lines.join("\n")}
                </pre>
              )}
            </section>
          </div>

          {/* The sky selector alone (founder, 2026-12-07): no «Background» caption, no pause and no «Reduced
              motion» box; the sky stays still when macOS's own Reduce motion is on. */}
          <div className="mt-[52px]">
            <fieldset aria-label={t("Background")} title={t("Decorative background: it does not affect the download")} className="flex w-fit gap-[3px] rounded-full border border-(--setup-line) bg-(--setup-panel-strong) p-[3px]">
              {(Object.keys(SKIES) as Sky[]).map((k) => (
                <label key={k} className="group relative cursor-pointer">
                  <input type="radio" name="sky" value={k} checked={sky === k} onChange={() => choose(k)} className="peer absolute size-px opacity-0" />
                  <span className="flex min-h-[34px] items-center rounded-full border border-transparent px-[13px] text-[11px] whitespace-nowrap text-(--setup-chip) group-hover:text-(--setup-ice-bright) peer-checked:border-(--setup-chip-line) peer-checked:bg-(--setup-chip-fill) peer-checked:text-(--setup-ice-bright) peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-(--setup-focus)">
                    {t(SKIES[k].title)}
                  </span>
                </label>
              ))}
            </fieldset>
          </div>
        </main>
      </div>
    </div>
  );
}

const STEP_INK: Record<StepState, string> = {
  waiting: "text-(--setup-waiting)",
  active: "text-white",
  done: "text-(--setup-ice)",
  warning: "text-(--setup-warning)",
  failed: "text-(--setup-failure)",
};

/** The approved 15 pt mark: a tick when done, a ring when current, hollow when waiting, «!» on a warning or a failure. */
function StepMark({ state }: { state: StepState }) {
  const fill = state === "done" ? setupColour("ice") : state === "warning" ? setupColour("warning") : state === "failed" ? setupColour("failure") : undefined;
  return (
    <span
      aria-hidden
      className="inline-grid size-[15px] shrink-0 place-content-center rounded-full border-[1.3px] text-[11px] leading-none font-bold text-(--setup-step-ink)"
      style={
        state === "active"
          ? {
              background: setupColour("ice"),
              borderColor: setupColour("ice"),
              boxShadow: `inset 0 0 0 3px ${setupColour("step-hole")}`,
            }
          : fill
            ? { background: fill, borderColor: fill }
            : { borderColor: setupColour("ring") }
      }
    >
      {state === "done" ? "✓" : fill ? "!" : ""}
    </span>
  );
}

/** A setup line said word by word, as Arc's welcome says its own (onboarding `Say`): the whole text for
 * screen readers, the words only how it looks. Reduce Motion shows it at once (index.css). */
function Words({ text }: { text: string }) {
  const all = words(text);
  return (
    <>
      <span className="sr-only">{text}</span>
      <span aria-hidden>
        {all.map((w, n) => (
          <span key={n} className="intro-word" style={{ animationDelay: `${wordDelay(n, all.length)}ms` }}>
            {w}{" "}
          </span>
        ))}
      </span>
    </>
  );
}

/** Earendel's symbol, as the approved snapshot draws it. */
function BrandSymbol() {
  return (
    <svg className="size-11" viewBox="0 0 576 576" aria-hidden>
      <g fill={setupColour("mark")} transform="translate(32 32)">
        <path d="M4 252 C7 115 118 4 256 4 C396 4 506 115 508 252 C496 300 442 330 391 321 C310 312 279 269 246 211 C217 157 196 114 157 117 C94 119 51 176 4 252 Z" />
        <path d="M4 278 C7 236 50 192 90 194 C146 196 175 254 209 298 C263 367 321 378 371 367 C440 352 486 320 508 278 C494 408 388 508 256 508 C118 508 4 411 4 278 Z" />
      </g>
    </svg>
  );
}

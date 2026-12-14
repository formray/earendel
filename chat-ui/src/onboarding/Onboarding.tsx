import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Check, Folder } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, cx, motionReduced, Spinner, Tip } from "@/kit";
import { AppsStep } from "./Apps";
import { IntroOrb } from "./IntroOrb";
import { IntroSky } from "./IntroSky";
import { dragRegion } from "@/frame/TopBar";
import { ABOUT_LIMIT, answersText, back, canContinue, displayPath, edit, fixedGreeting, LABELS, LAYOUTS, next, progress, QUESTIONS, start, stepOf, THEMES, type Answers, type Flow, type StepName } from "./model";
import type { OnboardingPorts } from "./ports";
import { orbMood, sayingMs, typed, wordDelay, words } from "./stage";

const field = "w-full rounded-lg border border-line bg-bg/70 px-3 py-2.5 text-center text-[15px] outline-none transition-colors focus:border-accent";

/**
 * The presentation (OnboardingView.swift): a short conversation with Arc over the chat, which takes no
 * click or key meanwhile. Each answer shows at once; Save keeps them, Skip changes nothing.
 */
export function Onboarding({ ports, onClose }: { ports: OnboardingPorts; onClose: () => void }) {
  const t = useT();
  const lang = useLang();
  const [flow, setFlow] = useState<Flow | null>(null);
  const [first, setFirst] = useState<Answers | null>(null);
  const [nameWanted, setNameWanted] = useState(false);
  const [scan, setScan] = useState<boolean | null>(null);
  const [done, setDone] = useState<{ greeting: string; incomplete: boolean } | null>(null);
  const [saving, setSaving] = useState(false);
  /** The services already connected, for the summary: kept apart so the apps step loads only once. */
  const setConnected = useCallback((connected: string[]) => setFlow((f) => f && { ...f, answers: { ...f.answers, connected } }), []);
  /** The person's typing, which moves the orb while it listens (IntroOrb). */
  const level = useRef(0);
  /** Where the last click was, so a colour or theme spreads from there. */
  const pointer = useRef({ x: 0, y: 0 });
  // The line Arc is saying now: it speaks while the words come in, then listens.
  const line = done ? done.greeting : flow ? t(QUESTIONS[stepOf(flow)]) : "";
  const [said, setSaid] = useState("");
  const speaking = !!line && line !== said;
  useEffect(() => {
    if (!line) return;
    const timer = setTimeout(() => setSaid(line), sayingMs(line));
    return () => clearTimeout(timer);
  }, [line]);

  useEffect(() => {
    let live = true;
    void ports.load().then((answers) => {
      if (!live) return;
      setFirst(answers);
      setFlow(start(ports.voice, answers));
    });
    return () => {
      live = false;
    };
  }, [ports]);

  if (!flow || !first) return <Shell>{<Spinner className="appear-late mx-auto" />}</Shell>;
  const step = stepOf(flow);
  const a = flow.answers;

  const change = (patch: Partial<Answers>) => {
    const answers = { ...a, ...patch };
    setFlow({ ...flow, answers });
    if ("accent" in patch) ripple(pointer.current, ports.accents.find((x) => x.id === answers.accent)?.color);
    if ("theme" in patch) ripple(pointer.current, themeColor(answers.theme));
    if ("accent" in patch || "theme" in patch || "layout" in patch) ports.preview({ accent: answers.accent, theme: answers.theme, layout: answers.layout });
  };
  const goOn = () => {
    if (!canContinue(flow)) return setNameWanted(true);
    setNameWanted(false);
    setFlow(next(flow));
  };
  const goBack = () => {
    const was = flow.answers;
    const f = back(flow);
    setFlow(f);
    if (f.answers !== was) ports.preview({ accent: f.answers.accent, theme: f.answers.theme, layout: f.answers.layout });
  };
  const skip = async () => {
    ports.restore();
    await ports.skip();
    onClose();
  };
  const save = async () => {
    setSaving(true);
    const incomplete = await ports.save(a, first).then(
      (r) => r.memoryFailures.length > 0,
      () => true,
    );
    setSaving(false);
    // The fixed line at once; the model's, when one already loaded says it within the host's 12 s.
    setDone({ greeting: fixedGreeting(a), incomplete });
    ports.greeting().then((line) => line && setDone((d) => (d ? { ...d, greeting: line } : d)), () => {});
  };

  if (done)
    return (
      <Shell header={t("Introduction complete")} pointerRef={pointer}>
        <IntroOrb mood={orbMood(speaking, false)} level={level} />
        <Say text={done.greeting} />
        {done.incomplete && <p className="text-center text-[13px] text-warn">{t("I could not save everything in memory: you will find it in Settings › Memory and backup.")}</p>}
        <div className="flex justify-center">
          <Button variant="primary" autoFocus onClick={onClose}>
            {t("Start")}
          </Button>
        </div>
      </Shell>
    );

  const [at, of] = progress(flow);
  const answered = flow.steps.slice(0, flow.editing ? 0 : flow.index);
  return (
    <Shell
      header={step === "summary" ? t("Summary") : t("Introduction · {at} of {of}", { at, of })}
      progress={step === "summary" ? null : [at, of]}
      pointerRef={pointer}
      skip={
        <Tip text={t("Closes the introduction without saving anything")}>
          <Button variant="quiet" onClick={() => void skip()} disabled={saving}>
            {t("Skip")}
          </Button>
        </Tip>
      }
    >
      {answered.length > 0 && step !== "summary" && (
        <ul aria-label={t("Your answers")} className="flex flex-wrap justify-center gap-1.5">
          {answered.map((s) => (
            <li key={s} className="intro-chip max-w-[14rem] truncate rounded-full border border-line bg-raised/70 px-3 py-1 text-[12.5px] text-muted">
              {answersText(lang, a, s, ports.accents, ports.home)}
            </li>
          ))}
        </ul>
      )}
      <IntroOrb mood={orbMood(speaking, saving)} level={level} small={step === "summary"} />
      <form
        className="space-y-5"
        onKeyDown={() => {
          level.current = typed(level.current);
        }}
        onSubmit={(e) => {
          e.preventDefault();
          if (step === "summary") void save();
          else goOn();
        }}
      >
        <Say key={step} text={t(QUESTIONS[step])} />
        <div key={`${step}-control`} className="intro-control">
          <StepControl step={step} flow={flow} ports={ports} scan={scan} nameWanted={nameWanted} change={change} onScan={setScan} onConnected={setConnected} onEdit={(s) => setFlow(edit(flow, s))} />
        </div>
        <div className="flex items-center justify-center gap-2 pt-2">
          {(flow.index > 0 || flow.editing) && (
            <Button variant="quiet" onClick={goBack} disabled={saving}>
              {t("Back")}
            </Button>
          )}
          <Button type="submit" variant="primary" disabled={saving}>
            {step === "summary" ? t("Save") : t("Continue")}
          </Button>
        </div>
      </form>
    </Shell>
  );
}

function Shell({ header, progress, skip, pointerRef, children }: { header?: string; progress?: [number, number] | null; skip?: ReactNode; pointerRef?: { current: { x: number; y: number } }; children: ReactNode }) {
  const t = useT();
  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("Arc’s introduction")}
      {...dragRegion}
      className="fixed inset-0 z-50 flex justify-center overflow-y-auto bg-bg/85 backdrop-blur-md"
      onPointerDown={(e) => {
        if (pointerRef) pointerRef.current = { x: e.clientX, y: e.clientY };
      }}
    >
      <IntroSky />
      <div {...dragRegion} className="relative flex min-h-full w-full max-w-xl flex-col gap-6 px-6 py-10">
        {header && (
          <div {...dragRegion} className="flex items-center justify-between gap-4">
            <p {...dragRegion} className="text-[12px] font-semibold tracking-wide text-faint uppercase">{header}</p>
            {progress && (
              <div aria-hidden className="flex flex-1 justify-center gap-1.5">
                {Array.from({ length: progress[1] }, (_, n) => (
                  <span key={n} className={cx("h-[3px] rounded-full transition-all duration-500", n < progress[0] ? "w-6 bg-accent" : "w-4 bg-line")} />
                ))}
              </div>
            )}
            {skip}
          </div>
        )}
        <div {...dragRegion} className="flex flex-1 flex-col justify-center gap-6">
          {children}
        </div>
      </div>
    </div>
  );
}

/**
 * Arc's line, said word by word (stage.ts). The whole sentence is there at once for screen readers and
 * search; the words are only how it looks.
 */
function Say({ text }: { text: string }) {
  const all = words(text);
  return (
    <p className="text-center text-[19px] leading-snug font-medium text-balance">
      <span className="sr-only">{text}</span>
      <span aria-hidden>
        {all.map((w, n) => (
          <span key={n} className="intro-word" style={{ animationDelay: `${wordDelay(n, all.length)}ms` }}>
            {w}{" "}
          </span>
        ))}
      </span>
    </p>
  );
}

/** The colour of a theme, for the circle that spreads when it is chosen. */
function themeColor(theme: string): string {
  const dark = theme === "dark" || (theme !== "light" && !!window.matchMedia?.("(prefers-color-scheme: dark)").matches);
  return dark ? "#111214" : "#ffffff";
}

/** A circle of colour that spreads from the click and fades: the choice reaches the whole window. */
function ripple(at: { x: number; y: number }, color: string | undefined) {
  if (!color || typeof document === "undefined" || motionReduced()) return;
  const size = Math.hypot(window.innerWidth, window.innerHeight) * 2;
  const el = document.createElement("div");
  el.setAttribute("aria-hidden", "true");
  Object.assign(el.style, { position: "fixed", left: `${at.x - size / 2}px`, top: `${at.y - size / 2}px`, width: `${size}px`, height: `${size}px`, borderRadius: "50%", background: color, opacity: "0.28", pointerEvents: "none", zIndex: "60", transform: "scale(0)" });
  document.body.appendChild(el);
  const run = el.animate?.([{ transform: "scale(0)", opacity: 0.28 }, { transform: "scale(1)", opacity: 0 }], { duration: 900, easing: "cubic-bezier(.4,0,.2,1)" });
  if (run) run.onfinish = () => el.remove();
  else el.remove();
}

function Choices<T extends string | boolean>({ label, value, options, onPick, swatch }: { label: string; value: T | null; options: { id: T; label: string; about?: string; color?: string }[]; onPick: (v: T) => void; swatch?: boolean }) {
  return (
    <div role="radiogroup" aria-label={label} className={cx("flex flex-wrap justify-center gap-2", !swatch && options.some((o) => o.about) && "flex-col")}>
      {options.map((o) => (
        <button
          key={String(o.id)}
          type="button"
          role="radio"
          aria-checked={value === o.id}
          aria-label={o.label}
          onClick={() => onPick(o.id)}
          className={cx(
            swatch ? "grid size-9 place-items-center rounded-full ring-offset-2 ring-offset-bg" : "rounded-lg border px-3.5 py-2 text-left text-[13.5px]",
            swatch ? value === o.id && "ring-2 ring-ink" : value === o.id ? "border-accent bg-accent-soft" : "border-edge bg-raised hover:border-accent/60",
          )}
          style={swatch ? { background: o.color } : undefined}
        >
          {swatch ? value === o.id && <Check size={15} className="text-white" aria-hidden /> : (
            <>
              <span className="font-medium">{o.label}</span>
              {o.about && <span className="block text-[12.5px] text-muted">{o.about}</span>}
            </>
          )}
        </button>
      ))}
    </div>
  );
}

function StepControl({ step, flow, ports, scan, nameWanted, change, onScan, onConnected, onEdit }: { step: StepName; flow: Flow; ports: OnboardingPorts; scan: boolean | null; nameWanted: boolean; change: (p: Partial<Answers>) => void; onScan: (yes: boolean) => void; onConnected: (titles: string[]) => void; onEdit: (s: StepName) => void }) {
  const t = useT();
  const lang = useLang();
  const a = flow.answers;
  switch (step) {
    case "name":
      return (
        <div className="space-y-2">
          <input autoFocus aria-label={t("Your name")} placeholder={t("Your name")} value={a.name} onChange={(e) => change({ name: e.target.value })} className={field} />
          <input aria-label={t("What should I call you (optional)")} placeholder={t("What should I call you (optional)")} value={a.callName} onChange={(e) => change({ callName: e.target.value })} className={field} />
          {nameWanted && (
            <p role="alert" className="text-center text-[12.5px] text-bad">
              {t("Write your name to continue.")}
            </p>
          )}
        </div>
      );
    case "accent":
      return <Choices swatch label={t(LABELS.accent)} value={a.accent} options={ports.accents.map((x) => ({ id: x.id, label: t(x.name), color: x.color }))} onPick={(accent) => change({ accent })} />;
    case "theme":
      return <Choices label={t(LABELS.theme)} value={a.theme} options={THEMES.map((x) => ({ id: x.id, label: t(x.label) }))} onPick={(theme) => change({ theme })} />;
    case "layout":
      return <Choices label={t(LABELS.layout)} value={a.layout} options={LAYOUTS.map((x) => ({ id: x.id, label: t(x.label), about: t(x.about) }))} onPick={(layout) => change({ layout })} />;
    case "apps":
      return <AppsStep ports={ports} allowed={scan} onAnswer={onScan} onConnected={onConnected} />;
    case "language":
      return <Choices label={t(LABELS.language)} value={a.language} options={[{ id: "it", label: "Italiano" }, { id: "en", label: t("English") }]} onPick={(language) => change({ language })} />;
    case "about":
      return <input autoFocus aria-label={t(LABELS.about)} maxLength={ABOUT_LIMIT} placeholder={t("For example: I build apps for the Mac and I want help with tests.")} value={a.about} onChange={(e) => change({ about: e.target.value })} className={field} />;
    case "folder":
      return (
        <div className="space-y-2">
          <div className="flex items-center justify-center gap-2">
            <Folder size={15} className="text-muted" aria-hidden />
            <span className="min-w-0 flex-1 truncate text-[13.5px]">{a.folder ? displayPath(a.folder, ports.home) : t("No folder chosen")}</span>
            {ports.pickFolder && (
              <Button onClick={() => void ports.pickFolder!().then((folder) => folder && change({ folder }))}>{t("Choose…")}</Button>
            )}
          </div>
          <p className="text-center text-[12.5px] text-muted">{t("The folder where you keep your projects. Earendel does not change it.")}</p>
        </div>
      );
    case "voice":
      return <Choices label={t(LABELS.voice)} value={a.voice} options={[{ id: true, label: t("Yes") }, { id: false, label: t("No") }]} onPick={(voice) => change({ voice })} />;
    case "summary":
      return (
        <ul aria-label={t("Summary")} className="divide-y divide-line rounded-xl border border-line bg-raised">
          {flow.steps
            .filter((s) => s !== "summary")
            .map((s) => (
              <li key={s} className="flex items-center gap-3 px-4 py-1">
                <span className="w-40 shrink-0 text-[12.5px] text-muted">{t(LABELS[s])}</span>
                <span className="min-w-0 flex-1 truncate text-[13.5px]">{answersText(lang, a, s, ports.accents, ports.home)}</span>
                <Button variant="quiet" aria-label={t("Edit {what}", { what: t(LABELS[s]) })} onClick={() => onEdit(s)}>
                  {t("Edit")}
                </Button>
              </li>
            ))}
        </ul>
      );
  }
}

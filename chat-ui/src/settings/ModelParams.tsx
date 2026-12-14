import { useEffect, useRef, useState } from "react";
import { useT } from "@/i18n/i18n";
import { Segmented, TextArea, cx, inputClass } from "@/kit";
import { Row } from "./controls";
import { normalize, PARAMS, stopList, stopText, type ChatParams, type NumberParam } from "./chatControls";

/** The kit's field look at a fixed width (`inputClass` is full width). */
const box = "rounded-control border border-line bg-bg outline-none transition-colors focus:border-accent focus:ring-2 focus:ring-accent/20";

// The editor of a set of ChatParams: the person's defaults in Settings › Chat, and one chat's own values where a
// chat sets them. It changes one key at a time (`onSet`, `undefined` = «Default», the key left out), so the
// caller builds the whole object from what it holds when the change arrives, not from this render's copy.

type OnSet = <K extends keyof ChatParams>(key: K, value: ChatParams[K] | undefined) => void;

/** The system prompt: saved when the person leaves the field, empty = none. */
export function SystemPromptField({ value, onSave, label }: { value: string; onSave: (v: string) => void; label: string }) {
  const t = useT();
  const draft = useDraft(value);
  return (
    <TextArea
      aria-label={label}
      rows={4}
      value={draft.value}
      placeholder={t("Enter system prompt here")}
      onChange={(e) => draft.set(e.target.value)}
      onBlur={() => draft.value !== value && onSave(draft.value)}
    />
  );
}

/** Every parameter in today's order: Default (the engine's) or Custom, and its value. */
export function ModelParams({ value, onSet }: { value: ChatParams; onSet: OnSet }) {
  const t = useT();
  return (
    <>
      {PARAMS.map((p) => {
        const custom = value[p.key] !== undefined;
        const label = t(p.label);
        return (
          <Row
            key={p.key}
            title={label}
            detail={t(p.detail)}
            below={custom ? p.kind === "stop" ? <StopField value={value.stop} label={label} onSet={(v) => onSet("stop", v)} /> : <NumberField p={p} value={value[p.key]!} label={label} onSet={(v) => onSet(p.key, v)} /> : undefined}
          >
            <Segmented
              label={t("{name}: default or custom", { name: label })}
              value={custom ? "custom" : "default"}
              options={[
                { id: "default", label: t("Default") },
                { id: "custom", label: t("Custom") },
              ]}
              onChange={(v) => (v === "default" ? onSet(p.key, undefined) : !custom && onSet(p.key, p.kind === "stop" ? [] : p.start))}
            />
          </Row>
        );
      })}
    </>
  );
}

/** A value being edited: follows the saved one until the person types, and again once it is saved. */
function useDraft<T>(value: T) {
  const [draft, setDraft] = useState(value);
  const last = useRef(value);
  useEffect(() => {
    if (value !== last.current) {
      last.current = value;
      setDraft(value);
    }
  }, [value]);
  return { value: draft, set: setDraft };
}

/** A slider beside a number field, as today; saved on release or when the field is left, not on every step. */
function NumberField({ p, value, label, onSet }: { p: NumberParam; value: number; label: string; onSet: (v: number) => void }) {
  const draft = useDraft(String(value));
  const commit = (text = draft.value) => {
    const v = text.trim() === "" ? null : normalize(p, Number(text));
    if (v === null) return draft.set(String(value));
    draft.set(String(v));
    if (v !== value) onSet(v);
  };
  const number = Number(draft.value);
  return (
    <div className="flex items-center gap-3">
      {p.slider !== false && (
        <input
          type="range"
          aria-label={label}
          min={p.min}
          max={p.max}
          step={p.step}
          value={Number.isFinite(number) ? number : value}
          onChange={(e) => draft.set(e.target.value)}
          onPointerUp={(e) => commit(e.currentTarget.value)}
          onKeyUp={(e) => commit(e.currentTarget.value)}
          onBlur={(e) => commit(e.currentTarget.value)}
          className="h-1.5 min-w-0 flex-1 cursor-pointer accent-accent"
        />
      )}
      <input
        type="number"
        aria-label={label}
        inputMode={p.integer ? "numeric" : "decimal"}
        min={p.min}
        max={p.slider === false ? undefined : p.max}
        step={p.integer ? 1 : "any"}
        value={draft.value}
        onChange={(e) => draft.set(e.target.value)}
        onBlur={() => commit()}
        onKeyDown={(e) => e.key === "Enter" && commit()}
        className={cx(box, p.slider === false ? "w-40" : "w-24", "shrink-0 px-2 py-1 text-center text-[13px] tabular-nums")}
      />
    </div>
  );
}

/** Today's stop field: sequences separated by commas. */
function StopField({ value, label, onSet }: { value: string[] | undefined; label: string; onSet: (v: string[]) => void }) {
  const t = useT();
  const saved = stopText(value);
  const draft = useDraft(saved);
  const commit = () => draft.value !== saved && onSet(stopList(draft.value));
  return (
    <input
      type="text"
      aria-label={label}
      placeholder={t("Enter stop sequence")}
      autoComplete="off"
      spellCheck={false}
      value={draft.value}
      onChange={(e) => draft.set(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
      className={cx(inputClass, "py-1.5 text-[13px]")}
    />
  );
}

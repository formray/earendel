import { useState, type ReactNode } from "react";
import { Variable } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Button, cx, Dialog, inputClass } from "@/kit";
import type { VariableField, VariableValue } from "@/state/chatVariables";
import { Tip } from "./common";

// Today's «Chat Variables» (MessageInput.svelte's button, InputVariablesModal.svelte's window), for the fields the
// chat's System Prompt defines.

export function ChatVariablesButton({ onOpen }: { onOpen: () => void }) {
  const t = useT();
  return (
    <Tip text={t("Chat variables")}>
      <button type="button" aria-label={t("Chat variables")} onClick={onOpen} className="inline-flex h-8 w-8 items-center justify-center rounded-lg text-muted hover:bg-panel hover:text-ink">
        <Variable size={16} />
      </button>
    </Tip>
  );
}

/** Today's input types that are one plain field of the same type. */
const PLAIN = new Set(["text", "date", "datetime-local", "email", "month", "number", "tel", "time", "url"]);

/** The window: one field per variable in the prompt's order, Cancel and Save. Save keeps every value shown. */
/** The chat variables' window; a picked Prompt's {{variables}} use it too, titled «Input Variables» as today. */
export function ChatVariablesDialog({
  fields,
  start,
  title,
  description,
  onSave,
  onClose,
}: {
  fields: VariableField[];
  start: Record<string, VariableValue>;
  title?: string;
  description?: string;
  onSave: (values: Record<string, VariableValue>) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [values, setValues] = useState(start);
  const set = (key: string, v: VariableValue) => setValues((x) => ({ ...x, [key]: v }));
  const submit = () => {
    const out: Record<string, VariableValue> = {};
    for (const [k, v] of Object.entries(values)) out[k] = typeof v === "string" ? v.replace(/\r\n/g, "\n") : v;
    onSave(out);
    onClose();
  };
  return (
    <Dialog title={title ?? t("Chat variables")} description={description ?? t("Values this chat’s system prompt uses.")} onClose={onClose}
      width={480}
      tall
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" type="submit" form="chat-variables">
            {t("Save")}
          </Button>
        </>
      }
    >
      <form
        id="chat-variables"
        className="space-y-3 pb-1"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        {fields.map((f) => (
          <VariableInput key={f.key} field={f} value={values[f.key] ?? ""} onChange={(v) => set(f.key, v)} />
        ))}
      </form>
    </Dialog>
  );
}

function VariableInput({ field: f, value, onChange }: { field: VariableField; value: VariableValue; onChange: (v: VariableValue) => void }) {
  const t = useT();
  const label = f.label ?? f.key;
  const id = `chat-variable-${f.key}`;
  const text = typeof value === "boolean" ? String(value) : String(value);
  const limits = { min: f.min, max: f.max, step: f.step, minLength: f.minlength, maxLength: f.maxlength, required: f.required };
  const number = (s: string) => (s.trim() === "" || !Number.isFinite(Number(s)) ? s : Number(s));
  let input: ReactNode;
  if (f.type === "select") {
    input = (
      <select id={id} className={cx(inputClass, "h-[38px]")} value={text} required={f.required} onChange={(e) => onChange(e.target.value)}>
        <option value="" disabled>
          {f.placeholder ?? t("Select an option")}
        </option>
        {(f.options ?? []).map((o) => (
          <option key={o} value={o}>
            {o}
          </option>
        ))}
      </select>
    );
  } else if (f.type === "checkbox") {
    input = (
      <label className="inline-flex items-center gap-2 text-[13.5px]">
        <input id={id} type="checkbox" className="size-4 accent-accent" checked={value === true || value === "true"} onChange={(e) => onChange(e.target.checked)} />
        {label}
      </label>
    );
  } else if (f.type === "color") {
    input = (
      <div className="flex items-center gap-2">
        <input type="color" aria-label={label} className="size-8 shrink-0 cursor-pointer rounded border border-edge bg-bg" value={/^#[0-9a-f]{6}$/i.test(text) ? text : "#000000"} onChange={(e) => onChange(e.target.value.toUpperCase())} />
        <input id={id} type="text" className={inputClass} placeholder={t("Enter hex color (e.g. #FF0000)")} value={text} required={f.required} autoComplete="off" onChange={(e) => onChange(e.target.value)} />
      </div>
    );
  } else if (f.type === "range") {
    input = (
      <div className="flex items-center gap-3">
        <input type="range" aria-label={label} className="h-1.5 min-w-0 flex-1 cursor-pointer accent-accent" min={f.min} max={f.max} step={f.step} value={Number(text) || 0} onChange={(e) => onChange(number(e.target.value))} />
        <input id={id} type="text" className={cx(inputClass, "w-24 text-right")} placeholder={t("Enter value")} value={text} required={f.required} autoComplete="off" onChange={(e) => onChange(number(e.target.value))} />
      </div>
    );
  } else if (f.type === "map") {
    // Today's map picker is marked experimental there; its coordinates field is kept.
    input = <input id={id} type="text" className={inputClass} placeholder={t("Enter coordinates (e.g. 51.505, -0.09)")} value={text} required={f.required} autoComplete="off" onChange={(e) => onChange(e.target.value)} />;
  } else if (PLAIN.has(f.type)) {
    input = <input id={id} type={f.type} className={cx(inputClass, "[color-scheme:light] dark:[color-scheme:dark]")} placeholder={f.placeholder ?? ""} value={text} autoComplete="off" {...limits} onChange={(e) => onChange(f.type === "number" ? number(e.target.value) : e.target.value)} />;
  } else {
    input = <textarea id={id} className={cx(inputClass, "min-h-20 resize-y leading-relaxed")} placeholder={f.placeholder ?? ""} value={text} required={f.required} minLength={f.minlength} maxLength={f.maxlength} onChange={(e) => onChange(e.target.value)} />;
  }
  return (
    <div>
      {f.type !== "checkbox" && (
        <label htmlFor={id} className="mb-1.5 block text-[12.5px] text-muted">
          {label}
          {f.required && <span className="ml-1 text-faint">* {t("required")}</span>}
        </label>
      )}
      {input}
    </div>
  );
}

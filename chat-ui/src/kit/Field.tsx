import { useEffect, useRef, useState, type InputHTMLAttributes, type TextareaHTMLAttributes } from "react";
import { cx } from "./cx";

const fieldBase =
  "rounded-control border border-edge bg-bg outline-none transition-colors placeholder:text-faint focus:border-accent focus:ring-2 focus:ring-accent/20 disabled:opacity-60";

/** The full-width input's classes, for inputs that cannot use `Input` (e.g. a Radix-controlled one). */
export const inputClass = cx(fieldBase, "w-full px-3 py-2 text-[13.5px]");

/** A one-line text input in the app's style. */
export function Input({ className, ...p }: InputHTMLAttributes<HTMLInputElement>) {
  return <input autoCorrect="off" spellCheck={false} {...p} className={cx(inputClass, className)} />;
}

/** A multi-line text input in the app's style. */
export function TextArea({ className, ...p }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...p} className={cx(inputClass, "min-h-20 resize-y leading-relaxed", className)} />;
}

/** A text field that saves when the person leaves it or presses Return (settings rows). */
export function Field({ value, onSave, label, placeholder, width = "w-56", type = "text" }: { value: string; onSave: (v: string) => void; label: string; placeholder?: string; width?: string; type?: "text" | "password" | "url" }) {
  const [draft, setDraft] = useState(value);
  const last = useRef(value);
  useEffect(() => {
    if (value !== last.current) {
      last.current = value;
      setDraft(value);
    }
  }, [value]);
  const commit = () => draft !== value && onSave(draft);
  return (
    <input
      type={type}
      value={draft}
      aria-label={label}
      placeholder={placeholder}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
      className={cx(fieldBase, width, "px-2.5 py-1 text-[13px]")}
    />
  );
}

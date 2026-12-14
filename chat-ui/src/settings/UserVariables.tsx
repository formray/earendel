import { useState } from "react";
import type { PatchSettings, Settings } from "@/contract";
import { msg, useT } from "@/i18n/i18n";
import { Button, Dialog, Input, TextArea } from "@/kit";
import { useStore } from "@/state/store";
import { HostMissing, Row } from "./controls";
import { saveSettings } from "./v1";

// The person's variables (today's Open WebUI Settings › Account › User Variables, Account.svelte v0.11.4): a list
// of key → text, each used in a system prompt as {{user.variables.key}}. Added and changed in a small window, as
// today; saved at once, like every other setting here (today waited for the Account page's Save).

/** Today's rule for a key: lowercase snake case. The host refuses any other (400, `error.field` «variables»). */
export const VARIABLE_KEY = /^[a-z][a-z0-9_]*$/;
/** The host's limits (protocol 1.34.0): one value in characters, and the whole map as `json.dumps` writes it. */
export const VALUE_MAX = 20_000;
export const MAP_MAX = 100_000;

/** The person's variables from GET /settings; `undefined` on a host without them (before 1.34.0). */
export function personVariables(s: Settings | undefined): Record<string, string> | undefined {
  if (!s || !("variables" in s)) return undefined;
  return (s as Settings & { variables?: Record<string, string> | null }).variables ?? {};
}

/** A string's length once quoted and escaped as Python's json.dumps writes it (ASCII only): the host's way of counting. */
function jsonLength(s: string): number {
  let n = 2;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c === 0x22 || c === 0x5c || c === 0x0a || c === 0x0d || c === 0x09 || c === 0x08 || c === 0x0c) n += 2;
    else if (c < 0x20 || c > 0x7e) n += 6; // \uXXXX, once per UTF-16 unit, so an emoji counts 12
    else n += 1;
  }
  return n;
}

/** The whole map's size as the host counts it: the length of `json.dumps(map)`, braces and ", " / ": " included. */
export function variablesSize(m: Record<string, string>): number {
  const entries = Object.entries(m);
  if (entries.length === 0) return 2;
  return entries.reduce((n, [k, v]) => n + jsonLength(k) + 2 + jsonLength(v), 2 + 2 * (entries.length - 1));
}

/** A value's length as the host counts it (Python's len: an emoji counts 1), with \r\n kept as the host keeps it, \n. */
const valueLength = (v: string) => [...v.replace(/\r\n/g, "\n")].length;

/**
 * The map after one change: the edited key keeps its place (a renamed one too), a new one goes last, `null`
 * removes `was`. Returns an English problem instead when the change is not allowed.
 */
export function withVariable(map: Record<string, string>, was: string | null, key: string | null, value = ""): Record<string, string> | string {
  if (key !== null) {
    if (!VARIABLE_KEY.test(key)) return msg("Variable keys must use lowercase snake case.");
    if (key !== was && key in map) return msg("Variable keys must be unique.");
    if (valueLength(value) > VALUE_MAX) return msg("A value can be at most 20,000 characters.");
  }
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(map)) {
    if (k === was) {
      if (key !== null) out[key] = value;
    } else out[k] = v;
  }
  if (was === null && key !== null) out[key] = value;
  if (variablesSize(out) > MAP_MAX) return msg("All variables together can be at most 100,000 characters.");
  return out;
}

/** The section: the count and Add, one row per variable with Edit, today's note on how to use them. */
export function UserVariables() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const map = personVariables(settings);
  const [editing, setEditing] = useState<{ was: string | null } | null>(null);
  if (!settings) return null;
  if (map === undefined) {
    return (
      <div className="px-4 py-3">
        <HostMissing what={t("User variables")} detail={t("Earendel’s host does not keep your variables yet. They will work when the host is updated; nothing has been changed.")} />
      </div>
    );
  }
  const entries = Object.entries(map);
  return (
    <>
      <Row
        item="userVariables"
        title={`${t("User variables")} · ${entries.length}`}
        below={
          entries.length === 0 ? (
            <p className="text-[12.5px] text-faint">{t("No user variables configured.")}</p>
          ) : (
            <ul className="divide-y divide-line rounded-control border border-line" aria-label={t("User variables")}>
              {entries.map(([k, v]) => (
                <li key={k} className="flex items-center gap-3 px-3 py-1.5">
                  <span className="shrink-0 font-mono text-[12.5px]">{k}</span>
                  <span className="min-w-0 flex-1 truncate text-[12.5px] text-muted">{v || t("Empty")}</span>
                  <Button variant="quiet" size="xs" aria-label={t("Edit {name}", { name: k })} onClick={() => setEditing({ was: k })}>
                    {t("Edit")}
                  </Button>
                </li>
              ))}
            </ul>
          )
        }
      >
        <Button size="sm" onClick={() => setEditing({ was: null })}>
          {t("Add")}
        </Button>
      </Row>
      {editing && <VariableDialog was={editing.was} value={editing.was === null ? "" : (map[editing.was] ?? "")} onClose={() => setEditing(null)} />}
    </>
  );
}

/** Today's Add/Edit window: key, value, Delete when editing, Cancel and Done. */
function VariableDialog({ was, value, onClose }: { was: string | null; value: string; onClose: () => void }) {
  const t = useT();
  const [key, setKey] = useState(was ?? "");
  const [text, setText] = useState(value);
  const [problem, setProblem] = useState<string | null>(null);
  const apply = (nextKey: string | null) => {
    const now = personVariables(useStore.getState().settings) ?? {};
    const next = withVariable(now, was, nextKey, text);
    if (typeof next === "string") return setProblem(next);
    void saveSettings({ variables: next } as PatchSettings);
    onClose();
  };
  return (
    <Dialog
      title={was === null ? t("Add User Variable") : t("Edit User Variable")}
      description={t("Use these in system prompts as {example}.", { example: "{{user.variables.key_name}}" })}
      onClose={onClose}
      footer={
        <>
          {was !== null && (
            <Button variant="quiet" onClick={() => apply(null)}>
              {t("Delete")}
            </Button>
          )}
          <span className="flex-1" />
          <Button variant="quiet" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" onClick={() => apply(key.trim())}>
            {t("Done")}
          </Button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          apply(key.trim());
        }}
      >
        <label className="block text-[12px] text-muted">
          {t("Key")}
          <Input className="mt-1 font-mono" value={key} aria-label={t("Variable key")} placeholder="key_name" autoComplete="off" onChange={(e) => (setKey(e.target.value), setProblem(null))} />
        </label>
        <label className="block text-[12px] text-muted">
          {t("Value")}
          <TextArea className="mt-1" rows={6} value={text} aria-label={t("Variable value")} placeholder={t("Value")} onChange={(e) => (setText(e.target.value), setProblem(null))} />
        </label>
        {problem && (
          <p role="alert" className="text-[12.5px] text-warn">
            {t(problem)}
          </p>
        )}
      </form>
    </Dialog>
  );
}

import { useEffect, useRef, useState } from "react";
import { Download, RotateCcw, Upload } from "lucide-react";
import { msg, plural, useLang, useT } from "@/i18n/i18n";
import { toast, useStore } from "@/state/store";
import { ConfirmDialog } from "@/kit";
import { ARC_DEFAULTS, arcExport, arcFromFile, NEEDS_APP, readArc, splitLoosening, writeArc, type ArcSettings } from "./arc";
import { applyArchive, exportArchive } from "./archive";
import { readOnePlan, writeOnePlan } from "./developer";
import { resetHostPrefs, resetPrefs, usePrefs, writeHostPrefs } from "./prefs";
import { shellCall } from "./shell";
import { saveSettings } from "./v1";

/** Writes Arc's choices: what a page may apply alone first, then what loosens, which only the app's own
 *  confirmation applies (N12.31). Returns what was applied and why a part was not (or null). */
async function applyArc(now: ArcSettings, patch: Partial<ArcSettings>): Promise<{ applied: Partial<ArcSettings>; problem: string | null }> {
  const { alone, loosening } = splitLoosening(now, patch);
  let at = now;
  if (Object.keys(alone).length) {
    const r = await writeArc(at, alone);
    if (!r.saved) return { applied: {}, problem: r.reason };
    at = r.saved;
  }
  if (!Object.keys(loosening).length) return { applied: alone, problem: null };
  const r = await writeArc(at, loosening);
  return r.saved ? { applied: patch, problem: null } : { applied: alone, problem: r.reason };
}

/** Why the host's choices could not be changed when its /preferences is not there (a host before 1.21.0). */
const HOST_PREFS_MISSING = msg("Earendel’s host does not keep them yet; nothing has been changed.");

/** How many of a file's choices of Arc's an import applied: those that differ from the defaults, as today. */
const counted = (applied: Partial<ArcSettings>) => Object.keys(arcExport({ ...ARC_DEFAULTS, ...applied })).length;

/** Export, Import and Reset under the sections (today's SettingsWindow footer). Arc's own choices go through
 *  the host's /arc-settings, the project engine through its /developer-settings. */
export function Footer() {
  const t = useT();
  const lang = useLang();
  const file = useRef<HTMLInputElement>(null);
  const [reset, setReset] = useState(false);
  const [allowed, setAllowed] = useState(0);
  const [dropAllowed, setDropAllowed] = useState(false);
  useEffect(() => {
    if (reset) void readArc().then((a) => setAllowed(a?.allow_commands.length ?? 0));
  }, [reset]);

  const exportFile = async () => {
    const [arc, onePlan] = await Promise.all([readArc(), readOnePlan()]);
    const text = exportArchive(useStore.getState().settings, { ...(arc ? { arc: arcExport(arc) } : {}), ...(onePlan === null ? {} : { one_plan_per_round: onePlan }) });
    const name = "earendel-settings.json";
    const save = shellCall("saveFile");
    if (save) {
      const path = await save({ title: t("Export the settings"), defaultName: name, filters: [{ name: "JSON", extensions: ["json"] }], text });
      if (path) toast(t("Settings exported."));
      return;
    }
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
    a.download = name;
    a.click();
    URL.revokeObjectURL(a.href);
  };

  const importFile = async (f: File) => {
    const r = applyArchive(await f.text(), useStore.getState().settings);
    if ("refused" in r) return toast(t(r.refused));
    if (Object.keys(r.v1).length) await saveSettings(r.v1);
    let applied = r.applied;
    let arcProblem: string | null = null;
    if (r.host.arc) {
      const now = await readArc();
      const a = now ? await applyArc(now, arcFromFile(r.host.arc)) : { applied: {}, problem: t("Arc’s settings could not be read.") };
      applied += counted(a.applied);
      arcProblem = a.problem;
    }
    const plan = r.host.one_plan_per_round;
    if (plan !== undefined && plan !== (await readOnePlan()) && (await writeOnePlan(plan)).saved === plan) applied += 1;
    // The host's /preferences takes them all or none (one bad value refuses the whole change).
    let prefsProblem: string | null = null;
    if (Object.keys(r.prefs).length) {
      const p = usePrefs.getState().host === "ready" ? await writeHostPrefs(r.prefs) : { ok: false as const, reason: t(HOST_PREFS_MISSING) };
      if (p.ok) applied += Object.keys(r.prefs).length;
      else prefsProblem = p.reason;
    }
    const said = [t("{n} settings imported.", { n: applied })];
    if (prefsProblem) said.push(t("The choices in the file that Earendel’s host keeps were not applied: {reason}", { reason: prefsProblem }));
    if (arcProblem === NEEDS_APP) said.push(t("Arc’s choices in the file that loosen its limits were not applied: that is confirmed in Earendel’s app."));
    else if (arcProblem) said.push(t("Arc’s settings in the file were not all applied: {reason}", { reason: t(arcProblem) }));
    toast(said.join(" "));
  };

  const resetAll = async () => {
    resetPrefs();
    const prefs = await resetHostPrefs();
    const now = useStore.getState().settings;
    await saveSettings({ appearance: "dark", tool_calls: "technical", ...(now ? { voice: { ...now.voice, enabled: false, voice: null } } : {}) });
    if (await readOnePlan()) await writeOnePlan(false);
    const arc = await readArc();
    const { allow_commands: _kept, ...fresh } = ARC_DEFAULTS;
    const problem = arc ? (await applyArc(arc, dropAllowed ? { ...fresh, allow_commands: [] } : fresh)).problem : t("Arc’s settings could not be read.");
    const said = [t("Settings reset to defaults.")];
    const prefsProblem = prefs?.ok ? null : prefs ? prefs.reason : t(HOST_PREFS_MISSING);
    if (prefsProblem) said.push(t("The choices Earendel’s host keeps were not reset: {reason}", { reason: prefsProblem }));
    if (problem === NEEDS_APP) said.push(t("Arc’s terminal and approvals were not loosened: that is confirmed in Earendel’s app."));
    else if (problem) said.push(t("Arc’s settings were not all reset: {reason}", { reason: t(problem) }));
    toast(said.join(" "));
  };

  const button = "flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-[12.5px] text-muted hover:bg-raised hover:text-ink";
  return (
    <div className="border-t border-line p-2">
      <button type="button" data-setting="settingsExport" className={button} onClick={() => void exportFile()}>
        <Download size={14} />
        {t("Export the settings")}
      </button>
      <button type="button" data-setting="settingsImport" className={button} onClick={() => file.current?.click()}>
        <Upload size={14} />
        {t("Import the settings")}
      </button>
      <button
        type="button"
        data-setting="settingsReset"
        className={button}
        onClick={() => {
          setDropAllowed(false);
          setReset(true);
        }}
      >
        <RotateCcw size={14} />
        {t("Reset to defaults")}
      </button>
      <input
        ref={file}
        type="file"
        accept="application/json,.json"
        hidden
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) void importFile(f);
        }}
      />
      {reset && (
        <ConfirmDialog
          title={t("Reset to defaults?")}
          text={
            <>
              {t("Notices, avatars, appearance, view, panels, filters, shortcuts, voice and Arc’s own choices go back to the initial choices. The language, chats, projects, memory and keys stay.")}
              {allowed > 0 && (
                <label className="mt-3 flex items-center gap-2">
                  <input type="checkbox" checked={dropAllowed} onChange={(e) => setDropAllowed(e.target.checked)} />
                  {plural(lang, allowed, "Also remove the {n} always-allowed command", "Also remove the {n} always-allowed commands")}
                </label>
              )}
            </>
          }
          action={t("Reset")}
          danger
          onConfirm={resetAll}
          onClose={() => setReset(false)}
        />
      )}
    </div>
  );
}

import { useEffect, useState } from "react";
import { Dialog } from "radix-ui";
import { ChevronDown } from "lucide-react";
import { ApiError } from "@/api/client";
import { useLang, useT } from "@/i18n/i18n";
import { Button, cx, inputClass, Menu, MenuItem, Select } from "@/kit";
import type { Routine, RoutineInput, RoutinesApi } from "./api";
import { clock, distinctNames, failure, FREQUENCIES, minuteOf, planOf, scheduleOf, TEMPLATES, when, WEEKDAYS, type Frequency, type Plan } from "./model";

const label = "mb-1 block text-[12.5px] font-medium";
/** A choice as wide as the fields around it. */
/** The project choice when there is none to choose: the kit's Select takes no empty value. */
const NONE = "none";
/** The request and the command go as typed: no smart quotes, dashes or corrections (RoutinesCheck.swift). */
const verbatim = { autoCorrect: "off", autoCapitalize: "off", spellCheck: false } as const;

/**
 * New or Edit routine (RoutinesView.swift `RoutineEditorView`): templates for a new one, the project fixed
 * once chosen, the schedule previewed by the host as it changes.
 */
export function RoutineEditor({ routine, projects, host, onSaved, onClose }: { routine: Routine | null; projects: { id: string; name: string }[]; host: RoutinesApi; onSaved: (saved: Routine | undefined) => void; onClose: () => void }) {
  const t = useT();
  const lang = useLang();
  const start = routine ? planOf(routine.schedule) : { kind: "daily" as Frequency, minute: 9 * 60, weekday: 0, hours: 2 };
  const [name, setName] = useState(routine?.name ?? "");
  const [request, setRequest] = useState(routine?.request ?? "");
  const [project, setProject] = useState(routine?.project_id ?? projects[0]?.id ?? "");
  const [kind, setKind] = useState<Frequency>(start.kind);
  const [weekday, setWeekday] = useState(start.weekday);
  const [time, setTime] = useState(clock(start.minute));
  const [hours, setHours] = useState(start.hours);
  const [monitor, setMonitor] = useState(routine?.monitor?.command ?? "");
  const [notes, setNotes] = useState(routine?.notes ?? "");
  /** The host's reading of the schedule, worded at draw time. */
  const [parsed, setParsed] = useState<{ text: string; next?: number | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const projectOptions = !projects.length
    ? [{ id: NONE, label: t("No project: import one from Projects") }]
    : [...(routine && !projects.some((p) => p.id === routine.project_id) ? [{ id: routine.project_id, label: routine.project_id }] : []), ...distinctNames(projects)];

  const minute = minuteOf(time);
  const timeValid = kind === "hours" || minute !== null;
  const plan: Plan = { kind, minute: minute ?? 9 * 60, weekday, hours };
  const schedule = scheduleOf(plan);
  const key = JSON.stringify(schedule);

  useEffect(() => {
    let live = true;
    host.parse(JSON.parse(key)).then(
      (r) => live && setParsed({ text: r.schedule_text, next: r.next_run }),
      () => live && setParsed(null),
    );
    return () => {
      live = false;
    };
  }, [host, key]);

  const apply = (index: number) => {
    const tpl = TEMPLATES[index];
    if (!tpl) return;
    setName(t(tpl.name));
    setRequest(t(tpl.request));
    setMonitor(tpl.monitor ?? "");
    setKind(tpl.plan.kind);
    setWeekday(tpl.plan.weekday);
    setTime(clock(tpl.plan.minute));
    setHours(tpl.plan.hours);
  };

  const save = async () => {
    if (!timeValid) return setError(failure(lang, "invalid_schedule_time"));
    if (!routine && !project) return setError(failure(lang, "invalid_project"));
    const input: RoutineInput = { name, request, schedule, notes, monitor_command: monitor.trim() };
    setSaving(true);
    try {
      const r = routine ? await host.edit(routine.id, input) : await host.create(project, input);
      onSaved(r.routine);
    } catch (e) {
      setError(failure(lang, e instanceof ApiError ? e.code : undefined));
    } finally {
      setSaving(false);
    }
  };

  const title = routine ? t("Edit routine") : t("New routine");
  return (
    <Dialog.Root open onOpenChange={(o) => !o && !saving && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/30" />
        <Dialog.Content className="fixed top-[calc(6vh/var(--ui-scale,1))] left-1/2 z-50 flex max-h-[calc(88vh/var(--ui-scale,1))] w-[min(560px,calc(94vw/var(--ui-scale,1)))] -translate-x-1/2 flex-col rounded-xl border border-line bg-raised shadow-2xl outline-none">
          <Dialog.Title className="border-b border-line px-5 py-3.5 text-[15px] font-semibold">{title}</Dialog.Title>
          <Dialog.Description className="sr-only">{title}</Dialog.Description>
          <form
            className="flex min-h-0 flex-1 flex-col"
            onSubmit={(e) => {
              e.preventDefault();
              void save();
            }}
          >
            <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
              {!routine && (
                <Menu
                  label={t("Templates")}
                  trigger={
                    <Button type="button" size="sm">
                      {t("Start from a template")}
                      <ChevronDown size={14} />
                    </Button>
                  }
                >
                  {TEMPLATES.map((tpl, i) => (
                    <MenuItem key={tpl.name} onSelect={() => apply(i)}>
                      {t(tpl.name)}
                    </MenuItem>
                  ))}
                </Menu>
              )}
              <div>
                <label className={label} htmlFor="routine-name">
                  {t("Name")}
                </label>
                <input id="routine-name" autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder={t("For example: Tests every morning")} className={inputClass} />
              </div>
              <div>
                <label className={label} htmlFor="routine-request">
                  {t("Request")}
                </label>
                <textarea id="routine-request" rows={4} value={request} onChange={(e) => setRequest(e.target.value)} {...verbatim} className={cx(inputClass, "resize-y")} />
              </div>
              <div>
                <p className={label}>{t("Project")}</p>
                <Select label={t("Project")} value={project || NONE} options={projectOptions} disabled={!!routine || !projects.length} onChange={setProject} wide />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <p className={label}>{t("Frequency")}</p>
                  <Select label={t("Frequency")} value={kind} options={FREQUENCIES.map((f) => ({ id: f.id, label: t(f.label) }))} onChange={setKind} wide />
                </div>
                {kind === "weekly" && (
                  <div>
                    <p className={label}>{t("Day")}</p>
                    <Select label={t("Day")} value={weekday} options={WEEKDAYS.map((d, i) => ({ id: i, label: t(d) }))} onChange={setWeekday} wide />
                  </div>
                )}
                {kind !== "hours" ? (
                  <div>
                    <label className={label} htmlFor="routine-time">
                      {t("Time")}
                    </label>
                    <input id="routine-time" value={time} onChange={(e) => setTime(e.target.value)} inputMode="numeric" aria-invalid={!timeValid} className={cx(inputClass, !timeValid && "border-bad")} />
                    <p className="mt-1 text-[11.5px] text-faint">{t("24-hour, for example 08:30")}</p>
                  </div>
                ) : (
                  <div>
                    <label className={label} htmlFor="routine-hours">
                      {t("Every (hours)")}
                    </label>
                    <input
                      id="routine-hours"
                      type="number"
                      min={1}
                      max={168}
                      value={hours}
                      onChange={(e) => setHours(Number(e.target.value))}
                      onBlur={() => setHours((h) => Math.min(168, Math.max(1, Math.round(h) || 1)))}
                      className={inputClass}
                    />
                  </div>
                )}
              </div>
              {parsed && (
                <p aria-live="polite" className="text-[12.5px] text-muted">
                  {t("{schedule}. Next run: {when}.", { schedule: parsed.text, when: parsed.next ? when(lang, parsed.next) : "—" })}
                </p>
              )}
              <div>
                <label className={label} htmlFor="routine-monitor">
                  {t("Check command")}
                </label>
                <input id="routine-monitor" value={monitor} onChange={(e) => setMonitor(e.target.value)} placeholder={t("Optional: for example python3 -m unittest")} {...verbatim} className={cx(inputClass, "font-mono text-[12.5px]")} />
              </div>
              <div>
                <label className={label} htmlFor="routine-notes">
                  {t("Routine notes")}
                </label>
                <textarea id="routine-notes" rows={3} value={notes} onChange={(e) => setNotes(e.target.value)} className={cx(inputClass, "resize-y")} />
              </div>
              <p className="text-[12px] leading-relaxed text-faint">
                {t("Arc runs it on the project like one of your requests, with the same checks, one at a time. If the Mac is asleep or Earendel is closed, it runs once when it opens again, marked “late”. With a check command, Arc works only when its output changes.")}
              </p>
            </div>
            <div className="flex items-center gap-2 border-t border-line px-5 py-3">
              {error && (
                <p role="alert" className="min-w-0 flex-1 text-[12.5px] text-bad">
                  {error}
                </p>
              )}
              <div className="ml-auto flex gap-2">
                <Button variant="quiet" onClick={onClose} disabled={saving}>
                  {t("Cancel")}
                </Button>
                <Button type="submit" variant="primary" disabled={saving}>
                  {t("Save")}
                </Button>
              </div>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

import { useState } from "react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Select } from "@/kit";
import { Group, HostMissing, Meter, NeedsApp, Row, type Say } from "./controls";
import { hostSend, useHostRead } from "./host";
import { windowId } from "@/state/windowId";
import { shellCall } from "./shell";
import { canStart, canStop, freedText, parseVerification, PROFILES, refusalText, running, statusLine, VERIFICATION_PATH, type Profile } from "./verification";

/** Diagnostics › Earendel check (today's VerificationWindow): start, follow and stop a check, free memory, the report. */
export function EarendelCheck() {
  const t = useT();
  const lang = useLang();
  const [chosen, setChosen] = useState<Profile>("quick");
  const [notice, setNotice] = useState<Say>(null);
  const [freeOffered, setFreeOffered] = useState(false);
  const [busy, setBusy] = useState(false);
  const [reportSay, setReportSay] = useState<Say>(null);
  const [polling, setPolling] = useState(false);
  // Once a second while a check runs, as the window did; slower otherwise.
  const read = useHostRead(VERIFICATION_PATH, parseVerification, { on: true, every: polling ? 1000 : 5000 });
  const v = read.data;
  if (running(v) !== polling) setPolling(running(v));
  const send = (path: string, body?: unknown) => hostSend("POST", path, body, { "X-Earendel-Window": windowId() });

  if (read.missing) {
    return (
      <Group>
        <Row item="verify" below={<HostMissing what={t("Earendel check")} />} />
      </Group>
    );
  }

  const start = async () => {
    setBusy(true);
    setNotice(null);
    setFreeOffered(false);
    const r = await send(`${VERIFICATION_PATH}/start`, { profile: chosen });
    setBusy(false);
    if (!r.ok) {
      setNotice({ text: refusalText(r.answer, lang), problem: true });
      setFreeOffered(r.answer.reason === "memory_unavailable");
    }
    read.reload();
  };
  const stop = async () => {
    setBusy(true);
    setNotice({ text: t("Stopping the check’s job…") });
    const r = await send(`${VERIFICATION_PATH}/stop`);
    setBusy(false);
    setNotice(r.ok ? null : { text: t("Stop not confirmed. The partial report is still available."), problem: true });
    read.reload();
  };
  // The engine's `POST /earendel/models/unload-idle`, sent by the app: the page cannot reach the engine.
  const unloadIdle = shellCall("freeMemory");
  const freeMemory = async (unload: NonNullable<typeof unloadIdle>) => {
    setBusy(true);
    const r = await unload().catch(() => undefined);
    setBusy(false);
    if (r?.status !== 200) return setNotice({ text: t("Memory not freed: the engine did not answer."), problem: true });
    const freed = freedText(r.answer, lang);
    setNotice({ text: freed.text, problem: freed.again });
    setFreeOffered(freed.again);
  };

  const openReport = shellCall("openVerificationReport");
  const exportReport = shellCall("exportVerification");
  const runId = v?.runId;
  const status = runId && v ? statusLine(v, lang) : v?.state === "busy" ? t("Another account’s check is running: yours can start when it ends.") : undefined;
  const unreachable = !!read.error && running(v);
  return (
    <>
      <Group footnote={t("Quick: at most 10 minutes. Extended: at most 60 minutes, three repetitions and pauses. Synthetic data only; nothing sent automatically.")}>
        <Row item="verify" say={notice}>
          <Select label={t("Check profile")} value={running(v) && v ? v.profile : chosen} options={PROFILES.map((p) => ({ id: p.id, label: t(p.label) }))} onChange={setChosen} disabled={busy || !canStart(v)} />
          {canStop(v) ? (
            <Button disabled={busy} onClick={() => void stop()}>
              {t("Stop")}
            </Button>
          ) : (
            <Button variant="primary" disabled={busy || !canStart(v)} onClick={() => void start()}>
              {t("Start check")}
            </Button>
          )}
          {freeOffered &&
            (unloadIdle ? (
              <Button disabled={busy} onClick={() => void freeMemory(unloadIdle)}>
                {t("Free memory")}
              </Button>
            ) : (
              <NeedsApp />
            ))}
        </Row>
        {(status || unreachable) && (
          <Row
            title={v?.restored ? t("Last check on this Mac") : t("Progress")}
            detail={unreachable ? undefined : status}
            say={unreachable ? { text: t("Backend not reachable. You can export the last partial report saved."), problem: true } : null}
          >
            {runId && v && <Meter fraction={v.cases.length / Math.max(1, v.total)} label={t("Cases done")} />}
          </Row>
        )}
      </Group>
      <Group title={t("Report")} footnote={runId ? t("Backend: results per case. Native rendering, downloads and another Mac: not observable by the runner.") : t("Backend coverage. Rendering, download dialogs and tests on another Mac are separate checks.")}>
        {v && v.cases.length > 0 && (
          <ul aria-label={t("Results per case")} className="max-h-64 overflow-auto border-b border-line px-4 py-3 font-mono text-[12px] leading-relaxed">
            {v.cases.map((c, i) => (
              <li key={`${c.id}-${i}`}>
                {c.id}: {c.outcome}
                {c.reason && ` · ${c.reason}`}
              </li>
            ))}
          </ul>
        )}
        <Row title={t("The run’s report")} detail={t("Final or partial results and the run’s diagnostics. No conversations or documents. Nothing sent automatically.")} say={reportSay}>
          {openReport && exportReport ? (
            <>
              <Button
                disabled={!runId}
                onClick={async () => {
                  if (!runId) return;
                  const shown = await openReport(runId).catch(() => false);
                  setReportSay(shown ? null : { text: t("This run has no report to show yet."), problem: true });
                }}
              >
                {t("Show report|check")}
              </Button>
              <Button
                disabled={!runId}
                onClick={async () => {
                  if (!runId) return;
                  // The app's own alert (VerificationWindow.swift exportReport); null is a cancelled save panel.
                  const done = await exportReport(runId).catch(() => ({ ok: false }));
                  if (done) setReportSay(done.ok ? { text: t("Report exported. Local archive saved. You can inspect it before sharing.") } : { text: t("Export failed. Choose a writable folder and try again."), problem: true });
                }}
              >
                {t("Export report…")}
              </Button>
            </>
          ) : (
            <NeedsApp />
          )}
        </Row>
      </Group>
    </>
  );
}

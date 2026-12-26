import { useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Notice, Select, Spinner, Switch, TextArea } from "@/kit";
import { SignInButton } from "./ChatGPTAccount";
import { isWarning, KINDS, outcome, parseCases, parsePlan, parsePreview, parseReport, problemText, type Preview, type Report } from "./caseDiagnostics";
import { accountProblem, accountText, CLOUD_PATH, modelIdValid } from "./cloud";
import { Group, Row } from "./controls";
import { hostSend, obj, useHostRead } from "./host";
import { openLink } from "./shell";

export function ChatGPTDiagnostics() {
  const t = useT();
  const lang = useLang();
  const list = useHostRead("/diagnostics/cases", parseCases);
  const [picked, pick] = useState("");
  const date = new Intl.DateTimeFormat(lang, { dateStyle: "short", timeStyle: "medium" });
  const choices = (list.missing || list.error ? [] : list.data ?? []).map(({ id, at, title }) => ({ id, label: [date.format(at), title.slice(0, 60)].filter(Boolean).join(" · ") }));
  const id = choices.find((c) => c.id === picked)?.id ?? choices[0]?.id;
  const empty = list.loading ? t("Loading…") : list.missing || list.error ? t("Could not read the local requests.") : t("Send a message in a chat to see its events here.");
  // Switching requests discards the previous symptom, preview, report and any pending callbacks.
  return <Review key={id} id={id} choices={choices} empty={empty} pick={pick} refresh={list.reload} />;
}

type ReviewProps = { id?: string; choices: { id: string; label: string }[]; empty: string; pick: (id: string) => void; refresh: () => void };

function Review({ id, choices, empty, pick, refresh }: ReviewProps) {
  const t = useT();
  const lang = useLang();
  const [symptom, setSymptom] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [problem, setProblem] = useState("");
  const feedback = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (problem || report) feedback.current?.scrollIntoView?.({ block: "nearest" });
  }, [problem, report]);
  const [phase, setPhase] = useState<"account" | "preview" | "send" | null>(null);
  const busy = phase !== null;
  const [selected, setSelected] = useState("");
  const read = useHostRead(CLOUD_PATH, parsePlan);
  const cloud = read.error || read.missing ? null : read.data;
  const account = cloud?.chatgpt;
  const authorized = cloud?.enabled && account?.state === "connected";
  const prefix = "cloud/chatgpt/";
  const options = authorized ? cloud.models
    .filter((m) => m.plan && m.name.startsWith(prefix) && modelIdValid(m.name.slice(prefix.length)))
    .map((m) => ({ id: m.name, label: m.label })) : [];
  const model = options.find((m) => m.id === selected)?.id ?? options[0]?.id;
  const { reload } = read;
  const connecting = account?.state === "connecting";
  const listing = authorized && !model;
  // The engine first returns the account and fetches its models in the background.
  // Refresh only the local account state. A case is never sent by an effect.
  useEffect(() => {
    if (!connecting && !listing) return;
    let attempts = 0;
    const timer = setInterval(() => {
      reload();
      if (!connecting && ++attempts >= 5) clearInterval(timer);
    }, 2000);
    return () => clearInterval(timer);
  }, [connecting, listing, reload]);

  const reset = () => {
    setPreview(null);
    setProblem("");
    setReport(null);
  };
  const configure = async (enable?: boolean) => {
    setPhase("account");
    setProblem("");
    setReport(null);
    const result = await (enable === undefined ? hostSend("POST", "/cloud/chatgpt/connect") : hostSend("POST", "/cloud/config", { enabled: enable }));
    if (!result.ok) setProblem(t("Could not update ChatGPT settings. Check the connection and try again."));
    reload();
    setPhase(null);
  };
  const prepare = async () => {
    if (!id || busy) return;
    reset();
    setPhase("preview");
    const result = await hostSend("POST", "/diagnostics/preview", { id, symptom });
    setPhase(null);
    const data = result.ok && parsePreview(result.value);
    if (data) setPreview(data);
    else setProblem(result.ok ? t(problemText(obj(result.value).problem)) : t("Could not read the local requests."));
  };
  const send = async () => {
    if (!id || !preview || !model || busy) return;
    setPhase("send");
    setProblem("");
    setReport(null);
    const result = await hostSend("POST", "/diagnostics/diagnose", { id, case: preview.case, symptom: preview.symptom, model, language: lang, confirmed: true });
    setPhase(null);
    const answer = result.ok && parseReport(result.value);
    if (answer) setReport(answer);
    else {
      const code = result.ok ? obj(result.value).problem : "network";
      if (code === "changed" || code === "sensitive") setPreview(null);
      setProblem(t(problemText(code)));
      reload();
    }
  };
  const accountLine = accountText(account, !!cloud?.enabled, lang);
  return (
    <>
      <Group>
        <Row item="diagnose" below={id ? <Select wide label={t("Request")} disabled={busy} value={id} options={choices} onChange={pick} /> : <p role="status" className="text-[13px] text-muted">{empty}</p>}>
          <Button size="sm" disabled={busy} onClick={() => { reset(); refresh(); }}><RefreshCw size={13} />{t("Refresh")}</Button>
        </Row>
        {id && (
          <Row
            title={t("What went wrong?")}
            detail={t("Optional. Leave out credentials, personal details and anything unrelated.")}
            below={
              <>
                <TextArea rows={2} maxLength={400} aria-label={t("What went wrong?")} disabled={busy} value={symptom} onChange={(e) => { reset(); setSymptom(e.target.value); }} />
                <div className="mt-2 flex items-center justify-between gap-2">
                  <span className="text-[12px] text-muted tabular-nums">{symptom.length}/400</span>
                  <Button variant={preview ? "plain" : "primary"} disabled={busy} onClick={prepare}>{phase === "preview" && <Spinner />}{t("Preview on this Mac")}</Button>
                </div>
              </>
            }
          />
        )}
      </Group>
      {preview && <LocalPreview data={preview} />}
      <Group title={t("Your ChatGPT plan")} footnote={t("Sending uses your plan allowance. If ChatGPT is unavailable, you can still inspect the local preview. Earendel never switches to a paid API key for diagnostics.")}>
        {cloud ? (
          <>
            <Row title={t("Use cloud models")} detail={t("This switch also applies to the model picker in chats.")}>
              <Switch label={t("Use cloud models")} disabled={busy} checked={cloud.enabled} onChange={configure} />
            </Row>
            <Row
              title={t("Account")}
              detail={accountProblem(account) ? undefined : accountLine}
              say={accountProblem(account) ? { text: accountLine, problem: true } : null}
              below={account?.state === "disconnected" && <p className="text-[12px] text-muted">{t("In the browser, allow Earendel to use your ChatGPT plan.")}</p>}
            >
              {account?.state === "connected" ? <Button onClick={() => openLink(account.usageUrl)}>{t("Manage usage")}</Button> : <SignInButton a={account} busy={busy || connecting} onSignIn={() => void configure()} />}
            </Row>
            {authorized && (
              <Row title={t("ChatGPT model")} detail={listing ? t("No plan models listed yet. Check your connection and refresh.") : undefined}
                below={model && <Select wide label={t("ChatGPT model")} disabled={busy} value={model} options={options} onChange={(v) => { setSelected(v); setReport(null); setProblem(""); }} />}>
                <Button size="sm" disabled={busy} onClick={reload}>{t("Refresh models")}</Button>
              </Row>
            )}
          </>
        ) : (
          <Row title={read.loading ? t("Loading…") : t("ChatGPT settings unavailable.")}>
            <Button disabled={busy} onClick={reload}>{t("Try again")}</Button>
          </Row>
        )}
        {preview && (
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <p className="min-w-40 flex-1 text-[12.5px] text-muted">{t("Only the preview and your description leave this Mac. Chat titles, messages and files stay here.")}</p>
            <Button variant="primary" disabled={!model || busy} onClick={send}>
              {phase === "send" ? <><Spinner />{t("Waiting for ChatGPT…")}</> : t("Send preview to ChatGPT")}
            </Button>
          </div>
        )}
      </Group>
      {(problem || report) && (
        <div ref={feedback}>
          {problem && <Notice>{problem}</Notice>}
          {report && <ReportView report={report} />}
        </div>
      )}
    </>
  );
}

function ProjectEvidence({ events }: { events: Preview["case"]["events"] }) {
  const t = useT();
  const calls = events.filter((event) => event.kind === "model");
  const last = calls.at(-1);
  if (!last) return null;
  if (!calls.some((e) => e.project_context)) {
    return <p className="text-muted">{t("Project context was not measured for this request.")}</p>;
  }
  const flags = ({ project_context: context }: Preview["case"]["events"][number]) => context ? (
    <dl className="flex flex-wrap gap-x-4 gap-y-1">
      {([
        [t("Project notes"), context.project_notes],
        [t("Recent work"), context.project_history],
        [t("Suggested check"), context.next_check],
      ] as const).map(([label, present]) => (
        <div key={label} className="flex gap-1">
          <dt className="text-muted">{label}</dt>
          <dd className="font-medium">{present ? t("Yes") : t("No")}</dd>
        </div>
      ))}
    </dl>
  ) : <p className="text-muted">{t("Not measured")}</p>;
  return (
    <section className="space-y-1 border-t border-line pt-3">
      <h4 className="font-medium">{t("Project context · Last model call")}</h4>
      {flags(last)}
      {calls.length > 1 && <details>
        <summary className="focus-ring cursor-pointer text-muted">{t("Earlier model calls")}</summary>
        {calls.slice(0, -1).map((call, index) => (
          <div className="my-1" key={index}>
            <p className="font-medium">{t("Call {index}", { index: index + 1 })}</p>
            {flags(call)}
          </div>
        ))}
      </details>}
      <p className="text-muted">{t("Earendel checks what it put in the message. A suggested check means the history included at least one. We cannot tell what the model read or used.")}</p>
    </section>
  );
}

function ToolEvidence({ sets }: { sets: Preview["case"]["toolsets"] }) {
  const t = useT();
  if (!sets?.length) return null;
  return (
    <div className="space-y-2 border-t border-line pt-3">
      {sets.map(({ scope, menus, partial, offered, requested, outside }) => (
        <section key={scope} className="space-y-1">
          <h4 className="font-medium">{scope === "chat" ? t("Chat tools") : t("Project tools")}</h4>
          {menus ? (
            <details open={offered.length <= 5}>
              <summary className="focus-ring cursor-pointer text-muted">
                {t("Tools offered · {count} · Model calls · {menus}", { count: offered.length, menus })}
              </summary>
              {offered.length > 0 && <p className="mt-1 wrap-anywhere">{offered.join(", ")}</p>}
            </details>
          ) : <p className="text-muted">{t("Available tools were not recorded.")}</p>}
          {(menus > 0 || requested.length > 0) && (
            <p className="wrap-anywhere">
              <span className="text-muted">{scope === "chat" ? t("Requested by the model") : t("Attempted in the project")} · </span>
              {requested.join(", ") || t("None recorded|diagnostics")}
            </p>
          )}
          {outside.length > 0 && <p className="wrap-anywhere text-warn">{t("Requested on a call where the tool was absent")} · {outside.join(", ")}</p>}
          {menus > 0 && partial && <p className="text-muted">{t("Some tool names or calls are missing from the record.")}</p>}
        </section>
      ))}
      <p className="text-muted">{t("An unused tool alone does not show a fault. Check the outcomes below to see which actions ran.")}</p>
    </div>
  );
}

function LocalPreview({ data }: { data: Preview }) {
  const t = useT();
  const c = data.case;
  const missing = t("Not recorded");
  const elapsed = (ms: number | null) => ms == null ? missing : ms + " ms";
  const has = (kind: keyof typeof KINDS) => c.events.some((e) => e.kind === kind);
  const downloads = c.events.filter((e) => e.kind === "download");
  const delegated = has("delegation") || has("proposal_request") || has("proposal_review");
  return (
    <Group title={t("Case preview")} footnote={delegated
      ? t("The agent’s instructions, tools and reply stay out of this preview. Completion alone does not verify the result.")
      : t("Times start at the request. First token refers to the first model call. A loaded preview does not verify the file. Opening it outside Earendel is not recorded.")}>
      <div className="space-y-3 px-4 py-3 text-[12.5px]">
        {data.symptom && <p className="whitespace-pre-wrap wrap-anywhere">{data.symptom}</p>}
        <dl className="grid grid-cols-2 gap-3">
          {[
            ...(delegated ? [] : [[t("Requested model"), c.requested], [t("Model used"), c.model]]),
            [t("Duration"), elapsed(c.duration_ms)],
            ...(delegated ? [] : [[t("First token"), elapsed(c.first_token_ms)]]),
            [t("Status"), t(outcome(c.status))],
          ].map(([label, value]) => <div key={label}><dt className="text-muted">{label}</dt><dd className="font-medium wrap-anywhere tabular-nums">{value ?? missing}</dd></div>)}
        </dl>
        <ProjectEvidence events={c.events} />
        <ToolEvidence sets={c.toolsets} />
        <div className="max-h-80 overflow-auto">
          <table className="w-full text-left text-[12px] tabular-nums">
            <thead className="sticky top-0 bg-raised text-muted">
              <tr>{[t("Elapsed"), t("Event"), t("Outcome"), t("Duration")].map((title) => <th className="pb-2 pr-2 font-medium" key={title}>{title}</th>)}</tr>
            </thead>
            <tbody>
              {c.events.map((e, i) => (
                <tr key={i} className="border-t border-line align-top">
                  <td className="py-2 pr-2">{elapsed(e.at_ms)}</td>
                  <td className="py-2 pr-2 wrap-anywhere">
                    <div>{t(KINDS[e.kind])}</div>
                    {e.kind === "job" && e.outcome !== "truncated"
                      ? <span className="text-muted">{t("Model in job log · {name}", { name: e.name ?? missing })}</span>
                      : e.name && <span className="text-muted">{e.kind === "check" && e.name === "helper_check" ? t("Helper check") : e.name}</span>}
                  </td>
                  <td className={"py-2 pr-2 " + (isWarning(e.outcome) ? "font-medium text-warn" : "")}>{t(outcome(e.outcome, e.kind))}</td>
                  <td className="py-2">{elapsed(e.duration_ms)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!delegated && <ul className="text-muted">
          {!has("write") && <li>{t("No file write recorded.")}</li>}
          {!has("attachment") && <li>{t("No attachment recorded.")}</li>}
          {!downloads.length && <li>{t("No download recorded.")}</li>}
          {downloads.length > 0 && downloads.every((e) => e.outcome === "requested") && <li>{t("Download requested. Save not confirmed.")}</li>}
          {!has("reopen") && <li>{t("No in-app preview recorded.")}</li>}
        </ul>}
        <details>
          <summary className="focus-ring cursor-pointer font-medium">{t("View exact data")}</summary>
          <pre className="mt-2 max-h-64 overflow-auto rounded-lg bg-panel p-3 text-[12px] whitespace-pre-wrap wrap-anywhere">{JSON.stringify(data, null, 2)}</pre>
        </details>
      </div>
    </Group>
  );
}

function ReportView({ report }: { report: Report }) {
  const t = useT();
  return (
    <div role="status">
      <Group title={t("ChatGPT response")} footnote={t("Review the suggestions yourself. Earendel does not run them or modify your files.")}>
        <Row title={t("Model used")} detail={report.model ?? t("Not recorded")} />
        {[[t("Facts"), report.facts], [t("Hypotheses"), report.hypotheses], [t("Missing evidence"), report.missing], [t("Next check"), report.next]].map(([label, value]) => (
          <Row key={label} title={label} detail={<p className="mt-1 leading-relaxed whitespace-pre-wrap wrap-anywhere text-ink">{value}</p>} />
        ))}
      </Group>
    </div>
  );
}

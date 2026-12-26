import { useEffect, useState, type ReactNode } from "react";
import { RefreshCw } from "lucide-react";
import { AlertDialog } from "radix-ui";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Notice, Select, Switch } from "@/kit";
import { ChatGPTAccountRow, SignInButton } from "./ChatGPTAccount";
import { accountProblem, BUDGETS, budgetFraction, budgetLine, CLOUD_PATH, dollars, parseBudget, parseCloud, providerLine, ready, spendingSource, type CloudState, type ProviderId } from "./cloud";
import { CloudHistory } from "./CloudHistory";
import { Group, HostMissing, Meter, Row, type Say } from "./controls";
import { hostSend, useHostRead } from "./host";
import { KeyProvider, type CloudWrite } from "./KeyProvider";
import { pref, setPref } from "./prefs";
import { ProviderCard } from "./ProviderCard";
import { settingsItem } from "./registry";
import { openLink } from "./shell";

const KEYED: { id: ProviderId; title: string }[] = [
  { id: "openai", title: "OpenAI" },
  { id: "anthropic", title: "Anthropic" },
  { id: "xai", title: "xAI" },
];
const OTHER = -1;

function ProviderList({ title, detail, children }: { title: string; detail: string; children: ReactNode }) {
  return (
    <section>
      <h2 className="px-1 text-[13px] font-semibold">{title}</h2>
      <p className="mt-1 mb-2 px-1 text-[12.5px] text-muted">{detail}</p>
      <div className="divide-y divide-line/55">{children}</div>
    </section>
  );
}

/** The cloud switch governs Arc chats. The API budget and external CLI accounts are separate. */
export function CloudProviders() {
  const t = useT();
  const lang = useLang();
  const read = useHostRead(CLOUD_PATH, parseCloud);
  // The state the last write answered, drawn over the reading it was made on.
  const [latest, setLatest] = useState<{ on?: CloudState | null; s?: CloudState }>({});
  const s = latest.on === read.data && latest.s ? latest.s : read.data;
  const [say, setSay] = useState<Say>(null);
  const [budgetSay, setBudgetSay] = useState<Say>(null);
  const [openCard, setOpenCard] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [accountFailed, setAccountFailed] = useState<string>();
  const [other, setOther] = useState<string | null>(null);
  const account = s?.chatgpt?.state;
  const [seen, setSeen] = useState(account);
  const [welcome, setWelcome] = useState(false);
  if (account !== seen) {
    setSeen(account);
    // Shown once, the first time the plan is connected (today's `EarendelChatGPTPlanWelcomed`).
    if (seen === "connecting" && account === "connected" && !pref("EarendelChatGPTPlanWelcomed")) setWelcome(true);
  }
  // While the person signs in in the browser, the page asks again every two seconds, as today.
  const { reload } = read;
  useEffect(() => {
    if (account !== "connecting") return;
    const id = setInterval(reload, 2000);
    return () => clearInterval(id);
  }, [account, reload]);

  // The meter is local to this Mac. Re-read it after another window used
  // a provider and when the engine starts a new day, without polling keys.
  useEffect(() => {
    if (busy || read.missing || account === "connecting") return;
    let timer: number;
    const schedule = () => {
      const now = new Date();
      const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
      timer = window.setTimeout(refresh, midnight.getTime() - now.getTime() + 150);
    };
    function refresh() {
      window.clearTimeout(timer);
      reload();
      schedule();
    }
    schedule();
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      window.clearTimeout(timer);
    };
  }, [busy, read.missing, account, reload]);

  const onOff = (st: CloudState) => (st.enabled ? t("Cloud models: on.") : t("Cloud models: off."));
  const master = (st: CloudState) => (st.enabled ? t("On: each chat can choose a cloud model in the model picker, in the “In the cloud” group.") : t("Arc chats use local models while cloud models are off."));
  const write: CloudWrite = async (path, body, done) => {
    const report = "daily_budget_usd" in body ? setBudgetSay : setSay;
    setBusy(true);
    const r = await hostSend("POST", path, body);
    setBusy(false);
    const next = r.ok ? parseCloud(r.value) : null;
    if (next) {
      setLatest({ on: read.data, s: next });
      // Without words of its own the row's description, already showing the new state, says it (as today).
      report(done ? { text: "daily_budget_usd" in body ? done : `${done} ${onOff(next)}` } : null);
      return true;
    }
    report({ text: t("Not saved: {error}", { error: r.ok ? t("error {code}", { code: 200 }) : r.reason }), problem: true });
    reload();
    return false;
  };
  const accountCall = async (path: string) => {
    setBusy(true);
    const r = await hostSend("POST", path);
    setBusy(false);
    const next = r.ok ? parseCloud(r.value) : null;
    if (!next) return setAccountFailed(t("Failed: {error}", { error: r.ok ? t("error {code}", { code: 200 }) : r.reason }));
    setAccountFailed(path.endsWith("disconnect") && r.ok && r.value.revoked === false ? t("Disconnected on this Mac, but OpenAI did not confirm the revocation: disconnect Earendel in ChatGPT › Settings › Security and sign-in too.") : undefined);
    setLatest({ on: read.data, s: next });
  };

  if (read.missing) return <HostMissing what={t("Cloud providers")} />;
  if (read.error) return <Notice tone="warn">{t("Cloud settings not available ({code}).", { code: read.error })}</Notice>;
  if (!s) return <p className="text-[13px] text-muted">{t("Loading…")}</p>;

  const quick = BUDGETS.findIndex((b) => Math.abs(b - s.budget) < 0.005);
  const choice = other !== null || quick < 0 ? OTHER : quick;
  const provider = (id: ProviderId) => s.providers.find((p) => p.id === id);
  const saveBudget = () => {
    const value = parseBudget(other ?? dollars(s.budget, lang).replace(" $", ""));
    if (value === undefined) return setBudgetSay({ text: t("Write a budget from 0 to 500 dollars, for example 2 or 2.50."), problem: true });
    void write("/cloud/config", { daily_budget_usd: value }, t("Budget saved.")).then((ok) => ok && setOther(null));
  };
  const pickBudget = (i: number) => {
    if (i === OTHER) return setOther(dollars(s.budget, lang).replace(" $", ""));
    setOther(null);
    void write("/cloud/config", { daily_budget_usd: BUDGETS[i] }, t("Budget saved."));
  };
  const card = (id: string) => ({ open: openCard === id, onOpen: (o: boolean) => setOpenCard(o ? id : null) });
  const activeSwitch = (id: ProviderId, label: string) => {
    const p = provider(id);
    if (!ready(p)) return openCard === id ? undefined : (
      <button type="button" className="focus-ring min-h-[34px] min-w-[76px] rounded-[10px] bg-panel px-3 py-1 font-medium hover:bg-line" onClick={() => setOpenCard(id)}>
        {id === "custom" ? t("Set up") : t("Connect")}
      </button>
    );
    return (
      <Switch
        label={t("{name} on", { name: label })}
        checked={!!p?.enabled}
        disabled={!s.enabled || busy}
        onChange={(on) => void write("/cloud/config", { [id]: { enabled: on } }, on ? t("{name} on: choose each chat’s model in the picker, in the “In the cloud” group.", { name: label }) : t("{name} off.", { name: label }))}
      />
    );
  };
  const understood = () => {
    setPref("EarendelChatGPTPlanWelcomed", true);
    setWelcome(false);
  };
  const a = s.chatgpt;
  const accountLine = () => {
    if (!a) return t("Not available with this model engine.");
    if (account === "plan_disabled") return t("Plan access required");
    if (account === "connecting") return t("Connecting in the browser…");
    if (account !== "connected") return t("Not connected");
    if (a.limitReached) return t("ChatGPT usage limit reached");
    return t("Connected") + (a.email ? ` · ${a.email}` : "");
  };
  return (
    <>
      <Group>
        <Row item="cloudModels" detail={master(s)} say={say}>
          <Switch label={t("Use cloud models")} checked={s.enabled} disabled={busy} onChange={(on) => void write("/cloud/config", { enabled: on })} />
        </Row>
      </Group>
      <ProviderList title={t("Subscription for Arc chats")} detail={t(settingsItem("accounts").detail)}>
        <ProviderCard
          id="chatgpt"
          title="ChatGPT"
          chip={t("Plus/Pro plan")}
          line={accountFailed ?? accountLine()}
          problem={!!accountFailed || accountProblem(a)}
          action={account === "connected" || openCard === "chatgpt" ? undefined : <SignInButton a={a} busy={busy} onSignIn={() => void accountCall("/cloud/chatgpt/connect")} />}
          {...card("chatgpt")}
        >
          <ChatGPTAccountRow
            a={a}
            cloudOn={s.enabled}
            busy={busy}
            failed={accountFailed}
            onSignIn={() => void accountCall("/cloud/chatgpt/connect")}
            onDisconnect={() => void accountCall("/cloud/chatgpt/disconnect")}
            open={openLink}
          />
        </ProviderCard>
      </ProviderList>
      <ProviderList title={t("API access for Arc chats")} detail={t("The daily budget covers API calls on this Mac. Subscription usage is separate.")}>
        {[...KEYED, { id: "custom" as const, title: t("Compatible endpoint") }].map(({ id, title }) => (
          <ProviderCard key={id} id={id} title={title} chip={id === "custom" ? t("Optional key") : t("API key")} line={providerLine(provider(id), id, s.enabled, lang)} action={activeSwitch(id, title)} {...card(id)}>
            <KeyProvider id={id} label={title} p={provider(id)} write={write} open={openLink} busy={busy} />
          </ProviderCard>
        ))}
        <Row item="cloud" detail={budgetLine(s, lang)} say={budgetSay} below={choice === OTHER && (
          <div className="flex flex-wrap items-center justify-end gap-2">
            <input
              value={other ?? dollars(s.budget, lang).replace(" $", "")}
              aria-label={t("Daily budget in dollars")}
              disabled={busy}
              onChange={(e) => { setBudgetSay(null); setOther(e.target.value); }}
              onKeyDown={(e) => e.key === "Enter" && saveBudget()}
              className="w-20 rounded-md border border-edge bg-raised px-2 py-1 text-right text-[13px] focus-visible:outline-2 focus-visible:outline-accent"
            />
            <Button variant="primary" disabled={busy} onClick={saveBudget}>{t("Save")}</Button>
          </div>
        )}>
          <Select
            label={t("Daily budget")}
            disabled={busy}
            value={choice}
            options={[...BUDGETS.map((b, i) => ({ id: i, label: t("{amount} a day", { amount: dollars(b, lang) }) })), { id: OTHER, label: t("Other…") }]}
            onChange={pickBudget}
          />
        </Row>
        <Row title={t("Spent today")} detail={spendingSource(s, lang)}>
          <Meter fraction={budgetFraction(s)} label={t("Spent today")} />
          <button type="button" className="focus-ring rounded-md p-1.5 text-muted hover:bg-panel hover:text-ink" aria-label={t("Refresh spending")} title={t("Refresh spending")} disabled={busy} onClick={reload}>
            <RefreshCw size={14} aria-hidden />
          </button>
        </Row>
        <CloudHistory state={s} />
      </ProviderList>
      <Group title={t("External agents")} footnote={t("Arc keeps its chat model. Each online agent uses its own account and may incur charges.")}>
        <Row item="externalAgents" />
        <Row title={t("To use Grok as Arc’s model, enter an xAI API key. For individual tasks, sign in to Grok Build and choose + → Delegate.")} />
      </Group>
      {welcome && (
        <AlertDialog.Root open onOpenChange={(o) => !o && understood()}>
          <AlertDialog.Portal>
            <AlertDialog.Overlay className="fixed inset-0 z-[60] bg-black/30" />
            <AlertDialog.Content className="fixed top-1/2 left-1/2 z-[61] w-[min(420px,calc(92vw/var(--ui-scale,1)))] -translate-x-1/2 -translate-y-1/2 rounded-2xl border border-line bg-raised p-5 shadow-2xl outline-none">
              <AlertDialog.Title className="text-[15px] font-semibold">{t("You are using your ChatGPT plan")}</AlertDialog.Title>
              <AlertDialog.Description className="mt-2 text-[13px] leading-relaxed text-muted">
                {t("Chats where you choose a ChatGPT model use your Plus or Pro plan. See and manage usage in ChatGPT › Settings › Usage.")}
              </AlertDialog.Description>
              <div className="mt-5 flex justify-end">
                <AlertDialog.Action asChild>
                  <Button variant="primary">{t("Got it")}</Button>
                </AlertDialog.Action>
              </div>
            </AlertDialog.Content>
          </AlertDialog.Portal>
        </AlertDialog.Root>
      )}
    </>
  );
}

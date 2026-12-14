import { useEffect, useMemo, useState } from "react";
import { onCommand, runCommand } from "@/frame/shell";
import { appLang, translate } from "@/i18n/i18n";
import { onboardingPorts, type ShellPart } from "@/onboarding/bind";
import { Onboarding } from "@/onboarding/Onboarding";
import { api, useStore } from "@/state/store";
import { CONNECTORS_PATH, parseListing, stateText } from "./connectors";
import { hostSend } from "./host";
import { lookPort } from "./onboardingLook";
import { shellCall } from "./shell";

/**
 * The presentation's three entry points (6a): the first launch, while the host's `onboarding_seen` is false;
 * Settings › General › Redo and Help › Replay, both the `onboarding` command. Closed, it does not open by
 * itself again in this window even before the host has the seen mark.
 */
export function OnboardingGate() {
  const seen = useStore((s) => s.settings?.onboarding_seen);
  const [asked, setAsked] = useState(false);
  const [closed, setClosed] = useState(false);
  // Opened for the first launch, it stays open when its own save marks it seen: its last step shows
  // the fixed line, then Arc's greeting (050-7.5), until the person closes it.
  const [firstLaunch, setFirstLaunch] = useState(false);
  useEffect(() => onCommand("onboarding", () => setAsked(true)), []);
  if (seen === false && !firstLaunch) setFirstLaunch(true);
  const facts = useShellFacts();
  const open = asked || ((seen === false || firstLaunch) && !closed);
  const ports = useMemo(() => (open && facts ? onboardingPorts(api(), lookPort(), shellPart(facts)) : null), [open, facts]);
  if (!ports) return null;
  return (
    <Onboarding
      ports={ports}
      onClose={() => {
        setAsked(false);
        setClosed(true);
      }}
    />
  );
}

type Facts = { home: string; voice: boolean };
/** In a plain browser paths show in full and the voice step shows. */
const BROWSER: Facts = { home: "", voice: true };

/** The home folder and whether the voice is in the app, from the shell's `info()` (gap C.3); undefined until
 *  the shell answered, so the presentation does not open with the wrong voice step. */
function useShellFacts(): Facts | undefined {
  const [facts, setFacts] = useState<Facts | undefined>(() => (shellCall("info") ? undefined : BROWSER));
  useEffect(() => {
    const info = shellCall("info");
    info?.()
      .then((i) => setFacts({ home: i.home ?? "", voice: i.voice ?? true }))
      .catch(() => setFacts(BROWSER));
  }, []);
  return facts;
}

/** What the shell gives the presentation; in a plain browser no folder picker and no scan. */
function shellPart(facts: Facts): ShellPart {
  const pick = shellCall("pickFiles");
  const scan = shellCall("scanMac");
  return {
    ...facts,
    pickFolder: pick && (async () => (await pick({ directory: true }))[0] ?? null),
    scanMac: scan,
    connectors: {
      list: async () => {
        const r = await hostSend("GET", CONNECTORS_PATH);
        if (!r.ok) throw new Error(r.reason);
        const lang = appLang();
        return parseListing(r.value).connectors.map((c) => ({ id: c.id, title: c.title, connected: c.state === "connected", state_text: translate(lang, stateText(c.state)) }));
      },
      open: (id) => void runCommand("open-page", `connectors/${id}`),
    },
  };
}

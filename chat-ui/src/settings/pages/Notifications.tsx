import { useEffect, useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Switch } from "@/kit";
import { Group, HostChoices, NeedsApp, Page, Row, type Say } from "../controls";
import { NOTICES, PREFS, setPref, usePref, usePrefs, type Notice } from "../prefs";
import { settingsItem } from "../registry";
import { shellCall } from "../shell";
import type { PageProps } from "./types";

export function Notifications({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 ? <MacOS /> : <ByType />}
    </Page>
  );
}

function MacOS() {
  const t = useT();
  const on = usePref("notifyWhenArcFinishes");
  const [permission, setPermission] = useState<"granted" | "denied" | "not-determined" | null>(null);
  const [say, setSay] = useState<Say>(null);
  const ask = shellCall("notificationPermission");
  const notify = shellCall("notify");
  const settings = shellCall("openNotificationSettings");
  useEffect(() => {
    void ask?.().then(setPermission);
  }, [ask]);
  const check = shellCall("testNotification");
  // The shell's check (today's postTest) asks macOS, reads the alert style and looks for the notice in the
  // Notification Centre; a shell without it gets today's test notice and the page's own permission check.
  const test = async () => {
    if (check) {
      const r = await check();
      return setSay({ text: r.reason ? `${r.text} ${r.reason}` : r.text, problem: r.result !== "shown" });
    }
    if (!notify) return;
    if (permission === "denied") return setSay({ text: t("macOS blocks Earendel’s notifications: allow them in System Settings › Notifications."), problem: true });
    await notify({ title: t("Test notification"), body: t("This is how Earendel’s notifications look. Choose which ones you get in Settings › Notifications.") });
    setSay({ text: t("Sent.") });
  };
  return (
    <Group>
      <Row item="notify" say={permission === "denied" ? { text: t("macOS blocks Earendel’s notifications."), problem: true } : null}>
        {settings && permission === "denied" && <Button onClick={() => void settings()}>{t("Open System Settings")}</Button>}
        <HostChoices place="inline" what={t("Earendel notifications")}>
          <Switch label={t("Earendel notifications")} checked={on} onChange={(v) => setPref("notifyWhenArcFinishes", v)} />
        </HostChoices>
      </Row>
      <Row item="testNotice" say={say}>
        {notify || check ? (
          <Button disabled={!on} onClick={() => void test()}>
            {t("Test notification")}
          </Button>
        ) : (
          <NeedsApp />
        )}
      </Row>
    </Group>
  );
}

function ByType() {
  const t = useT();
  const on = usePref("notifyWhenArcFinishes");
  const values = usePrefs((s) => s.values);
  return (
    <Group footnote={on ? undefined : t("Earendel notifications are off: turn them on in macOS notifications.")}>
      <HostChoices place="row" what={t("Notifications")}>
      {NOTICES.map((k) => {
        const key = `EarendelNotify.${k}` as const;
        return (
          <Row key={k} item={`notice.${k}`}>
            <Switch label={t(settingsItem(`notice.${k}`)!.title)} disabled={!on} checked={(values[key] ?? PREFS[key].standard) as boolean} onChange={(v) => setPref(key, v)} />
          </Row>
        );
      })}
      </HostChoices>
    </Group>
  );
}

/** Whether a notice of this kind should reach macOS (ArcActivity: the master switch and the kind). */
export function wantsNotice(kind: Notice, values = usePrefs.getState().values): boolean {
  const key = `EarendelNotify.${kind}` as const;
  return ((values.notifyWhenArcFinishes ?? PREFS.notifyWhenArcFinishes.standard) && (values[key] ?? PREFS[key].standard)) as boolean;
}

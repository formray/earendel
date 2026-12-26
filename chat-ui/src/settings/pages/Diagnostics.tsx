import { useState } from "react";
import { RefreshCw } from "lucide-react";
import { msg, useT } from "@/i18n/i18n";
import { errorText, refreshSystem, toast, useStore } from "@/state/store";
import { Badge, Button, cx } from "@/kit";
import { Group, NeedsApp, Page, Row, type Say } from "../controls";
import { ChatGPTDiagnostics } from "../ChatGPTDiagnostics";
import { EarendelCheck } from "../EarendelCheck";
import { shellCall } from "../shell";
import type { PageProps } from "./types";

/** The host's readiness codes (chat_v1.rs `readiness`) in a sentence; an unknown one is shown as sent. */
const REASON: Record<string, string> = {
  engine_unreachable: msg("The model engine is not answering."),
  no_chat_model: msg("No chat model is installed."),
  setup_running: msg("Setup is still running."),
};

export function Diagnostics({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <Check />}
      {sub === 1 && <Runtime />}
      {sub === 2 && <ChatGPTDiagnostics />}
    </Page>
  );
}

/** Earendel check (the Verify window) and the state the chat API reports. */
function Check() {
  const t = useT();
  const sys = useStore((x) => x.system);
  const stream = useStore((x) => x.appStream);
  const [busy, setBusy] = useState(false);
  const yes = (b: boolean) => <Badge tone={b ? "ok" : "warn"}>{b ? t("ready") : t("not ready")}</Badge>;
  return (
    <>
      <EarendelCheck />
      <Group title={t("Now")}>
        {sys && (
          <>
            <Row title={t("Host")} detail={t("Protocol {p} · host {v}", { p: sys.protocol, v: sys.host_version })}>
              {yes(sys.ready.host)}
            </Row>
            <Row title={t("Engine")}>{yes(sys.ready.engine)}</Row>
            <Row title={t("Models")} detail={sys.reasons.length ? sys.reasons.map((r) => (REASON[r] ? t(REASON[r]) : r)).join(" ") : undefined}>
              {yes(sys.ready.models)}
            </Row>
          </>
        )}
        <Row title={t("Live updates")}>
          <Badge tone={stream === "open" ? "ok" : "warn"}>{stream === "open" ? t("connected") : t("reconnecting")}</Badge>
        </Row>
        <Row title={t("Check again")}>
          <Button
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              await refreshSystem().catch((e) => toast(errorText(e)));
              setBusy(false);
            }}
          >
            <RefreshCw size={14} className={cx(busy && "arc-spin")} />
            {t("Check again")}
          </Button>
        </Row>
      </Group>
    </>
  );
}

function Runtime() {
  const t = useT();
  const exportIt = shellCall("exportDiagnostics");
  const [say, setSay] = useState<Say>(null);
  return (
    <Group>
      <Row item="export" say={say}>
        {exportIt ? (
          <Button
            onClick={async () => {
              const r = await exportIt().catch(() => ({ ok: false }));
              if (!r) return;
              setSay(
                r.ok
                  ? { text: t("Diagnostics exported. Local archive saved. You can inspect it before sharing.") }
                  : { text: t("Export failed. Check the folder's space and permissions, then try again. The previous file was not replaced."), problem: true },
              );
            }}
          >
            {t("Export…")}
          </Button>
        ) : (
          <NeedsApp />
        )}
      </Row>
    </Group>
  );
}

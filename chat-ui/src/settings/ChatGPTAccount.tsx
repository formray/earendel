import { useState } from "react";
import { useLang, useT } from "@/i18n/i18n";
import { Badge, Button, ConfirmDialog } from "@/kit";
import { accountButton, accountProblem, accountText, connected, type ChatGPTAccount } from "./cloud";
import { Row } from "./controls";

/** «Continue with ChatGPT»: signs in in the browser (the engine opens it), or again. */
export function SignInButton({ a, busy, onSignIn }: { a?: ChatGPTAccount; busy: boolean; onSignIn: () => void }) {
  const t = useT();
  return (
    <Button variant="primary" disabled={!a || busy} onClick={onSignIn}>
      {t(accountButton(a))}
    </Button>
  );
}

/** The ChatGPT card's row (today's ProviderAccounts): where the account stands, manage usage, disconnect, sign in. */
export function ChatGPTAccountRow({
  a,
  cloudOn,
  busy,
  failed,
  onSignIn,
  onDisconnect,
  open,
}: {
  a?: ChatGPTAccount;
  cloudOn: boolean;
  busy: boolean;
  failed?: string;
  onSignIn: () => void;
  onDisconnect: () => void;
  open: (url: string) => void;
}) {
  const t = useT();
  const lang = useLang();
  const [asking, setAsking] = useState(false);
  const isConnected = connected(a);
  const text = failed ?? accountText(a, cloudOn, lang);
  const problem = !!failed || accountProblem(a);
  return (
    <Row title={t("Account")} detail={problem ? undefined : text} say={problem ? { text, problem } : null}
      below={
        <div className="flex flex-wrap items-center gap-2">
          {isConnected && <Button onClick={() => open(a!.usageUrl)}>{t("Manage usage")}</Button>}
          {isConnected && (
            <Button disabled={busy} onClick={() => setAsking(true)}>
              {t("Disconnect")}
            </Button>
          )}
          {a?.state !== "connected" && <SignInButton a={a} busy={busy} onSignIn={onSignIn} />}
        </div>
      }
    >
      {isConnected && <Badge tone="ok">{t("Connected")}</Badge>}
      {asking && (
        <ConfirmDialog
          title={t("Disconnect ChatGPT?")}
          text={t("Earendel revokes the access and removes it from the Keychain. Chats that use ChatGPT will answer with Arc on the Mac.")}
          action={t("Disconnect")}
          danger
          onConfirm={onDisconnect}
          onClose={() => setAsking(false)}
        />
      )}
    </Row>
  );
}

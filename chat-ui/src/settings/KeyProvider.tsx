import { useState } from "react";
import { ExternalLink } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, Switch } from "@/kit";
import { addressValid, chosenModels, KEY_PAGES, offerLine, parseOffers, priceText, ready, type CloudOffer, type CloudProvider, type ProviderId } from "./cloud";
import { Row, type Say } from "./controls";
import { hostSend } from "./host";

/** A write to `/cloud/…`: the new state is drawn, `done` said with it; false when the host refused. */
export type CloudWrite = (path: string, body: Record<string, unknown>, done?: string) => Promise<boolean>;

const input = "h-8 min-w-0 flex-1 rounded-control border border-line bg-raised px-2 py-1 text-[13px] placeholder:text-faint focus-visible:outline-2 focus-visible:outline-accent";

/**
 * The rows of a provider used with a key, or of a compatible endpoint (today's CloudSettingsView
 * section): its address (endpoint), the models the key can use, the key.
 */
export function KeyProvider({ id, label, p, write, open, busy }: { id: ProviderId; label: string; p?: CloudProvider; write: CloudWrite; open: (url: string) => void; busy: boolean }) {
  const t = useT();
  const lang = useLang();
  const custom = id === "custom";
  const isReady = ready(p);
  const saved = !!p?.hasKey;
  const [offers, setOffers] = useState<CloudOffer[]>([]);
  const [listSay, setListSay] = useState<Say>(null);
  const [editing, setEditing] = useState(false);
  const [key, setKey] = useState("");
  const [keySay, setKeySay] = useState<Say>(null);
  const [address, setAddress] = useState<string | null>(null);
  const [addressSay, setAddressSay] = useState<Say>(null);
  const [forgetting, setForgetting] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const pending = busy || refreshing;
  // Offers belong to the key or address they were asked for: none until the provider is ready again.
  const shown = isReady ? offers : [];

  const saveOffers = async (list: CloudOffer[]) => {
    const ok = await write("/cloud/config", { [id]: { enabled: true, models: chosenModels(list) } }, t("{name} models saved: they appear in the chat’s model picker, in the “In the cloud” group.", { name: label }));
    if (ok) setOffers(list);
  };
  const resetList = () => {
    setOffers([]);
    setListSay(null);
  };
  const connect = async () => {
    setRefreshing(true);
    setListSay({ text: custom ? t("Checking available models…") : t("Asking {name} which models your key can use…", { name: label }) });
    const r = await hostSend("POST", "/cloud/connect", { provider: id });
    setRefreshing(false);
    const got = r.ok ? parseOffers(r.value) : undefined;
    if (!got) return setListSay({ text: t("Not connected: {error}", { error: r.ok ? t("error {code}", { code: 200 }) : r.reason }), problem: true });
    // Suggestions become active only once the host confirms their first save.
    setOffers(got.first ? got.offers.map((o) => ({ ...o, chosen: false })) : got.offers);
    const n = got.offers.length;
    if (custom) {
      setListSay({ text: n === 0 ? t("No chat models available at this endpoint.") : n === 1 ? t("1 model available.") : t("{n} models available.", { n }) });
    } else setListSay({
      text:
        n === 0
          ? t("{name} offers no chat models to this key.", { name: label })
          : n === 1
            ? t("1 model is available for your key. You can turn it on in the chat’s model picker.")
            : t("{n} models for your key. Turn on the ones you want in the chat’s model picker.", { n }),
    });
    if (got.first && got.offers.some((o) => o.chosen)) await saveOffers(got.offers);
  };
  const pick = (index: number, on: boolean) => {
    const next = offers.map((o, i) => (i === index ? { ...o, chosen: on } : o));
    void saveOffers(next);
  };
  const drop = (model: string) => void write("/cloud/config", { [id]: { models: p!.models.filter((m) => m.id !== model).map((m) => ({ id: m.id, label: m.label })) } });
  const closeEditor = () => {
    setKey("");
    setKeySay(null);
    setEditing(false);
  };
  const saveKey = async () => {
    const value = key.trim();
    setKey("");
    if (!value) return setKeySay({ text: t("First paste the key."), problem: true });
    setKeySay(null);
    if (await write("/cloud/key", { provider: id, key: value }, t("Key saved in the macOS Keychain."))) {
      closeEditor();
      resetList();
    }
  };
  const saveAddress = async () => {
    if (saved || pending) return;
    const url = (address ?? p?.baseUrl ?? "").trim();
    if (!addressValid(url)) return setAddressSay({ text: t("The address starts with https://, or with http://127.0.0.1 for a server on this Mac."), problem: true });
    setAddressSay(null);
    if (await write("/cloud/config", { custom: { base_url: url, enabled: true } }, t("Address saved."))) {
      if (url !== p?.baseUrl) resetList();
      setAddress(null);
    }
  };

  const keyHelp = KEY_PAGES[id];
  const editor = !saved || editing;
  return (
    <>
      {custom && (
        <Row title={t("Address")} detail={t("What the server gives for its OpenAI-compatible API, without /v1.")} say={addressSay}
          below={
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={address ?? p?.baseUrl ?? ""}
                disabled={pending}
                readOnly={saved}
                aria-label={t("Address")}
                placeholder={t("https://… or http://127.0.0.1:1234")}
                onChange={(e) => setAddress(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void saveAddress()}
                className={input}
              />
              {saved ? <span className="text-muted">{t("Remove the endpoint key first.")}</span> : <>
                <Button variant="primary" disabled={pending} onClick={() => void saveAddress()}>{t("Save address")}</Button>
                {p?.baseUrl && <Button variant="quiet" disabled={pending} onClick={() => setForgetting(true)}>{t("Forget address")}</Button>}
              </>}
            </div>
          }
        />
      )}
      {isReady && (
        <Row title={t("{name} models", { name: label })} detail={listSay && !listSay.problem ? listSay.text : t("Refresh the list of available models.")} say={listSay?.problem ? listSay : null}>
          <Button disabled={pending} onClick={() => void connect()}>{t("Refresh")}</Button>
        </Row>
      )}
      {shown.length > 0
        ? shown.map((o, i) => (
            <Row key={o.id} title={o.label} detail={offerLine(o, lang)}>
              <Switch label={o.label} checked={o.chosen} disabled={pending} onChange={(on) => pick(i, on)} />
            </Row>
          ))
        : isReady &&
          p!.models.map((m) => (
            <Row key={m.id} title={m.label} detail={priceText(m, lang)}>
              <Switch label={m.label} checked disabled={pending} onChange={(on) => !on && drop(m.id)} />
            </Row>
          ))}
      <Row
        title={t("API key")}
        detail={custom ? t("Optional: only if the server asks for it.") : saved ? t("Saved in the macOS Keychain: it is no longer shown.") : t("No key")}
        say={keySay}
        below={
          editor && (
            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <input
                  type="password"
                  disabled={pending}
                  value={key}
                  aria-label={t("{name} API key", { name: label })}
                  placeholder={t("Paste the key ({hint})", { hint: custom ? t("optional") : HINT[id] })}
                  onChange={(e) => setKey(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && void saveKey()}
                  className={`font-mono ${input}`}
                />
                <Button variant="primary" disabled={pending} onClick={() => void saveKey()}>
                  {t("Save key")}
                </Button>
              </div>
              {(keyHelp || editing) && (
                <div className="flex flex-wrap items-center gap-2">
                  {keyHelp && (
                    <Button variant="quiet" onClick={() => open(keyHelp)}>
                      {t("Create a key…")}
                      <ExternalLink size={12} />
                    </Button>
                  )}
                  {editing && <Button disabled={pending} onClick={closeEditor}>{t("Cancel")}</Button>}
                  {editing && saved && (
                    <Button variant="danger" disabled={pending} onClick={() => setRemoving(true)}>
                      {t("Remove")}
                    </Button>
                  )}
                </div>
              )}
            </div>
          )
        }
      >
        {saved && !editing && <Button onClick={() => setEditing(true)}>{t("Edit")}</Button>}
      </Row>
      {id === "anthropic" && <Row title={t("Claude subscription")} detail={t("Arc chats use an Anthropic API key. To assign a task to Claude Code, sign in separately in Terminal → Sessions.")} />}
      {forgetting && (
        <ConfirmDialog
          title={t("Forget this address?")}
          text={t("Its models will disappear from the chat picker.")}
          action={t("Disconnect endpoint")}
          danger
          onConfirm={async () => {
            if (await write("/cloud/config", { custom: { forget_address: true } }, t("Address removed."))) {
              resetList();
              closeEditor();
              setAddress(null);
              setAddressSay(null);
            }
          }}
          onClose={() => setForgetting(false)}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={t("Remove the {name} key?", { name: label })}
          text={t("Chats that use {name} will answer with Arc on the Mac until you save another one.", { name: label })}
          action={t("Remove the key")}
          danger
          onConfirm={async () => {
            closeEditor();
            if (await write("/cloud/key", { provider: id, remove: true }, t("Key removed from the Keychain."))) resetList();
          }}
          onClose={() => setRemoving(false)}
        />
      )}
    </>
  );
}

/** What each provider's keys start with, as a hint in the field (not checked: the provider checks). */
const HINT: Record<ProviderId, string> = { anthropic: "sk-ant-…", openai: "sk-…", xai: "xai-…", custom: "" };

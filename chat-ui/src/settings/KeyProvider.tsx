import { useState } from "react";
import { ExternalLink } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, Switch } from "@/kit";
import { addressValid, chosenModels, KEY_PAGES, offerLine, parseOffers, priceText, ready, type CloudOffer, type CloudProvider, type ProviderId } from "./cloud";
import { Row, type Say } from "./controls";
import { hostSend } from "./host";

/** A write to `/cloud/…`: the new state is drawn, `done` said with it; false when the host refused. */
export type CloudWrite = (path: string, body: Record<string, unknown>, done?: string) => Promise<boolean>;

const input = "rounded-md border border-line bg-raised px-2 py-1 text-[13px] placeholder:text-faint focus-visible:outline-2 focus-visible:outline-accent";

/**
 * The rows of a provider used with a key, or of a compatible endpoint (today's CloudSettingsView
 * section): its address (endpoint), the models the key can use, the key.
 */
export function KeyProvider({ id, label, p, write, open }: { id: ProviderId; label: string; p?: CloudProvider; write: CloudWrite; open: (url: string) => void }) {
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
  const [removing, setRemoving] = useState(false);
  // Offers belong to the key or address they were asked for: none until the provider is ready again.
  const shown = isReady ? offers : [];

  const saveOffers = (list: CloudOffer[]) =>
    void write("/cloud/config", { [id]: { enabled: true, models: chosenModels(list) } }, t("{name} models saved: they appear in the chat’s model picker, in the “In the cloud” group.", { name: label }));
  const connect = async () => {
    setListSay({ text: t("Asking {name} which models your key can use…", { name: label }) });
    const r = await hostSend("POST", "/cloud/connect", { provider: id });
    const got = r.ok ? parseOffers(r.value) : undefined;
    if (!got) return setListSay({ text: t("Not connected: {error}", { error: r.ok ? t("error {code}", { code: 200 }) : r.reason }), problem: true });
    setOffers(got.offers);
    const n = got.offers.length;
    setListSay({
      text:
        n === 0
          ? t("{name} offers no chat models to this key.", { name: label })
          : n === 1
            ? t("1 model is available for your key. You can turn it on in the chat’s model picker.")
            : t("{n} models for your key. Turn on the ones you want in the chat’s model picker.", { n }),
    });
    if (got.first && got.offers.some((o) => o.chosen)) saveOffers(got.offers);
  };
  const pick = (index: number, on: boolean) => {
    const next = offers.map((o, i) => (i === index ? { ...o, chosen: on } : o));
    setOffers(next);
    saveOffers(next);
  };
  const drop = (model: string) => void write("/cloud/config", { [id]: { models: p!.models.filter((m) => m.id !== model).map((m) => ({ id: m.id, label: m.label })) } });
  const saveKey = async () => {
    const value = key.trim();
    setKey("");
    if (!value) return setKeySay({ text: t("First paste the key."), problem: true });
    setKeySay(null);
    setEditing(false);
    setOffers([]);
    await write("/cloud/key", { provider: id, key: value }, t("Key saved in the macOS Keychain."));
  };
  const saveAddress = async () => {
    const url = (address ?? p?.baseUrl ?? "").trim();
    if (!addressValid(url)) return setAddressSay({ text: t("The address starts with https://, or with http://127.0.0.1 for a server on this Mac."), problem: true });
    setAddressSay(null);
    if (url !== p?.baseUrl) setOffers([]);
    if (await write("/cloud/config", { custom: { base_url: url, enabled: true } }, t("Address saved."))) setAddress(null);
  };

  const keyHelp = KEY_PAGES[id];
  const editor = !saved || editing;
  return (
    <>
      {custom && (
        <Row title={t("Address")} detail={t("What the server gives for its OpenAI-compatible API, without /v1.")} say={addressSay}>
          <input
            value={address ?? p?.baseUrl ?? ""}
            aria-label={t("Address")}
            placeholder={t("https://… or http://127.0.0.1:1234")}
            onChange={(e) => setAddress(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void saveAddress()}
            className={`w-60 ${input}`}
          />
          <Button variant="primary" onClick={() => void saveAddress()}>
            {t("Save address")}
          </Button>
        </Row>
      )}
      {isReady && (
        <Row title={t("{name} models", { name: label })} detail={listSay && !listSay.problem ? listSay.text : t("Refresh the list of available models.")} say={listSay?.problem ? listSay : null}>
          <Button onClick={() => void connect()}>{t("Refresh")}</Button>
        </Row>
      )}
      {shown.length > 0
        ? shown.map((o, i) => (
            <Row key={o.id} title={o.label} detail={offerLine(o, lang)}>
              <Switch label={o.label} checked={o.chosen} onChange={(on) => pick(i, on)} />
            </Row>
          ))
        : isReady &&
          p!.models.map((m) => (
            <Row key={m.id} title={m.label} detail={priceText(m, lang)}>
              <Switch label={m.label} checked onChange={(on) => !on && drop(m.id)} />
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
                  value={key}
                  aria-label={t("{name} API key", { name: label })}
                  placeholder={t("Paste the key ({hint})", { hint: custom ? t("optional") : HINT[id] })}
                  onChange={(e) => setKey(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && void saveKey()}
                  className={`w-64 font-mono ${input}`}
                />
                <Button variant="primary" onClick={() => void saveKey()}>
                  {t("Save key")}
                </Button>
              </div>
              {(keyHelp || editing) && (
                <div className="flex items-center gap-2">
                  {keyHelp && (
                    <Button variant="quiet" onClick={() => open(keyHelp)}>
                      {t("Create a key…")}
                      <ExternalLink size={12} />
                    </Button>
                  )}
                  {editing && <Button onClick={() => setEditing(false)}>{t("Cancel")}</Button>}
                  {editing && saved && (
                    <Button variant="danger" onClick={() => setRemoving(true)}>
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
      {id === "anthropic" && <Row title={t("Claude subscription")} detail={t("Anthropic doesn’t allow it in other apps: a key is needed here.")} />}
      {removing && (
        <ConfirmDialog
          title={t("Remove the {name} key?", { name: label })}
          text={t("Chats that use {name} will answer with Arc on the Mac until you save another one.", { name: label })}
          action={t("Remove the key")}
          danger
          onConfirm={() => {
            setEditing(false);
            void write("/cloud/key", { provider: id, remove: true }, t("Key removed from the Keychain."));
          }}
          onClose={() => setRemoving(false)}
        />
      )}
    </>
  );
}

/** What each provider's keys start with, as a hint in the field (not checked: the provider checks). */
const HINT: Record<ProviderId, string> = { anthropic: "sk-ant-…", openai: "sk-…", xai: "xai-…", custom: "" };

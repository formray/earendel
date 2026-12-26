import { useState } from "react";
import { Check } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { CLOUD_PATH } from "./cloud";
import { HostMissing, type Say } from "./controls";
import { FALLBACK_SLOTS, parseFallback, parseNamed } from "./fallback";
import { hostSend, useHostRead } from "./host";
import { ModelLogo } from "./ModelLogo";

/** Models › Fallback: which slot answers on the Mac when a cloud request fails. */
export function Fallback() {
  const t = useT();
  const cloud = useHostRead(CLOUD_PATH, parseFallback);
  const named = useHostRead("/reasoning", parseNamed);
  const [chosen, setChosen] = useState<{ on?: string; id: string }>();
  const [saving, setSaving] = useState(false);
  const [say, setSay] = useState<Say>(null);
  const current = chosen && chosen.on === cloud.data ? chosen.id : cloud.data;

  const use = async (id: string) => {
    setSaving(true);
    const r = await hostSend("POST", "/cloud/config", { fallback_model: id });
    setSaving(false);
    if (r.ok && parseFallback(r.value) === id) {
      setChosen({ on: cloud.data, id });
      setSay(null);
    } else {
      setSay({ text: r.ok ? t("Not saved. Try again.") : t("The engine did not answer: the fallback stays the one from before."), problem: true });
      cloud.reload();
    }
  };

  if (cloud.missing || named.missing) return <HostMissing what={t("The fallback model")} />;
  const error = cloud.error ?? named.error;
  if (error) return <p role="alert" className="text-[13px] text-warn">{t("Cloud settings not available ({code}).", { code: error })}</p>;
  return (
    <section>
      <h2 className="px-1 text-[13px] font-semibold">{t("On the Mac")}</h2>
      <p className="mt-1 mb-2 px-1 text-[12.5px] text-muted">{t("The fallback model generates the answer on the Mac even when a cloud request fails.")}</p>
      <ul aria-label={t("On the Mac")} className="divide-y divide-line/55 text-[12.5px]">
        {FALLBACK_SLOTS.map(({ id, slot }, i) => {
          const model = named.data?.[id]?.trim();
          const selected = current === id;
          return (
            <li key={id} data-setting={i === 0 ? "fallbackModel" : undefined} aria-current={selected ? "true" : undefined}
              className="flex min-h-[60px] items-center gap-2 py-2 pl-1 data-[found=true]:bg-accent-soft/60">
              <ModelLogo model={{ name: model ?? "" }} />
              <div className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <p className="text-[14px] font-semibold">{model || slot}</p>
                <p className="text-muted">{named.data && !model ? t("Not available") : model && slot}</p>
              </div>
              {selected ? (
                <span className="flex max-w-[45%] items-center gap-1 font-medium text-accent">
                  <Check size={15} aria-hidden className="shrink-0" />
                  {t("Fallback model")}
                </span>
              ) : (
                <button type="button" aria-label={`${t("Use as fallback")} · ${model || slot}`}
                  className="focus-ring min-h-[34px] max-w-[45%] rounded-[10px] bg-panel px-3 py-1 font-medium enabled:hover:bg-line disabled:opacity-45"
                  disabled={cloud.loading || named.loading || saving || !model} onClick={() => void use(id)}>
                  {t("Use as fallback")}
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {say && <p role="alert" className="mt-2 px-1 text-[12.5px] text-warn">{say.text}</p>}
    </section>
  );
}

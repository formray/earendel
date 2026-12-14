import { useState } from "react";
import { CircleCheck } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { Badge, Button } from "@/kit";
import { CLOUD_PATH } from "./cloud";
import { Group, HostMissing, Row, type Say } from "./controls";
import { FALLBACK_SLOTS, parseFallback, parseNamed } from "./fallback";
import { hostSend, useHostRead } from "./host";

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
    if (r.ok) {
      setChosen({ on: cloud.data, id });
      setSay(null);
    } else setSay({ text: t("The engine did not answer: the fallback stays the one from before."), problem: true });
  };

  if (cloud.missing) return <HostMissing what={t("The fallback model")} />;
  return (
    <Group title={t("On the Mac")} footnote={t("The fallback model generates the answer on the Mac even when a cloud request fails.")}>
      {FALLBACK_SLOTS.map(({ id, slot }, i) => {
        const title = named.data?.[id] || slot;
        const selected = current === id;
        return (
          <Row key={id} item={i === 0 ? "fallbackModel" : undefined} title={title} detail={named.data && !(id in named.data) ? t("Not available") : slot} say={i === 0 ? say : null}>
            {selected ? (
              <Badge tone="accent">
                <CircleCheck size={12} />
                {t("Fallback model")}
              </Badge>
            ) : (
              <Button aria-label={`${t("Use as fallback")} · ${title}`} disabled={current === undefined || saving || !named.data || !(id in named.data)} onClick={() => void use(id)}>
                {t("Use as fallback")}
              </Button>
            )}
          </Row>
        );
      })}
    </Group>
  );
}

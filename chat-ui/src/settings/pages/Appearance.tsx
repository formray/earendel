import { Check } from "lucide-react";
import { useT, msg } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { cx, Segmented, Select, Switch } from "@/kit";
import { Group, Page, Row } from "../controls";
import { applyLayout, currentLayout, LAYOUTS, type Layout } from "../layout";
import { ACCENTS, CODE_FONTS, hex, resolveAccent, THEMES, UI_FONTS, type Accent, type Theme } from "../look";
import { PREFS, setPref, usePref, usePrefs } from "../prefs";
import { useDark } from "../useLook";
import { saveSettings } from "../v1";
import type { PageProps } from "./types";

const percent = <T extends number>(values: readonly T[]) => values.map((v) => ({ id: v, label: `${v} %` }));

export function Appearance({ sub, title, summary }: PageProps) {
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && <ThemeAndColor />}
      {sub === 1 && <Text />}
      {sub === 2 && <Code />}
      {sub === 3 && <Density />}
      {sub === 4 && <Chat />}
      {sub === 5 && <Motion />}
      {sub === 6 && <Window />}
    </Page>
  );
}

function ThemeAndColor() {
  const t = useT();
  const appearance = useStore((s) => s.settings?.appearance ?? "system");
  const theme = usePref("EarendelTheme") as Theme;
  const accent = usePref("EarendelAccent") as Accent;
  const dark = useDark();
  return (
    <Group>
      <Row item="theme">
        <Segmented
          label={t("Light or dark")}
          value={appearance as "system" | "light" | "dark"}
          options={[{ id: "system", label: t("System") }, { id: "light", label: t("Light") }, { id: "dark", label: t("Dark") }]}
          onChange={(v) => void saveSettings({ appearance: v })}
        />
      </Row>
      <Row
        item="palette"
        below={
          <div role="radiogroup" aria-label={t("Theme")} className="grid grid-cols-3 gap-2">
            {(Object.keys(THEMES) as Theme[]).map((id) => {
              const c = THEMES[id][dark ? "dark" : "light"];
              const chosen = id === theme;
              return (
                <button
                  key={id}
                  type="button"
                  role="radio"
                  aria-checked={chosen}
                  title={`${t(THEMES[id].about)} ${THEMES[id].licence}`}
                  onClick={() => setPref("EarendelTheme", id)}
                  className={cx("overflow-hidden rounded-lg border text-left focus-visible:outline-2 focus-visible:outline-accent", chosen ? "border-accent ring-1 ring-accent" : "border-edge")}
                >
                  <div className="flex h-12" style={{ background: hex(c.page) }}>
                    <div className="w-1/4" style={{ background: hex(c.side) }} />
                    <div className="flex flex-1 flex-col justify-center gap-1 px-2">
                      <div className="h-1.5 w-3/4 rounded" style={{ background: hex(c.text), opacity: 0.8 }} />
                      <div className="h-1.5 w-1/2 rounded" style={{ background: hex(c.accent) }} />
                    </div>
                  </div>
                  <div className="flex items-center justify-between px-2 py-1 text-[12px]">
                    {t(THEMES[id].name)}
                    {chosen && <Check size={13} className="text-accent" />}
                  </div>
                </button>
              );
            })}
          </div>
        }
      />
      <Row item="accent">
        <div role="radiogroup" aria-label={t("Accent color")} className="flex gap-2">
          {(Object.keys(ACCENTS) as Accent[]).map((id) => {
            const shown = resolveAccent(theme, id, dark).accent;
            const kept = id !== "earendel" && shown !== (dark ? ACCENTS[id].dark : ACCENTS[id].light);
            return (
              <button
                key={id}
                type="button"
                role="radio"
                aria-checked={id === accent}
                aria-label={t(ACCENTS[id].name)}
                title={kept ? t("{name}: not readable on this theme, the theme’s own accent stays.", { name: t(ACCENTS[id].name) }) : t(ACCENTS[id].name)}
                onClick={() => setPref("EarendelAccent", id)}
                className={cx("h-6 w-6 rounded-full border-2 focus-visible:outline-2 focus-visible:outline-accent", id === accent ? "border-ink" : "border-transparent")}
                style={{ background: hex(dark ? ACCENTS[id].dark : ACCENTS[id].light) }}
              />
            );
          })}
        </div>
      </Row>
    </Group>
  );
}

function Text() {
  const t = useT();
  return (
    <Group>
      <Row item="interfaceFont">
        <Select label={t("Interface font")} value={usePref("EarendelInterfaceFont")} options={(Object.keys(UI_FONTS) as (keyof typeof UI_FONTS)[]).map((id) => ({ id, label: t(UI_FONTS[id].name) }))} onChange={(v) => setPref("EarendelInterfaceFont", v)} />
      </Row>
      <Row item="interfaceScale">
        <Select label={t("Interface scale")} value={usePref("EarendelInterfaceScale")} options={percent(PREFS.EarendelInterfaceScale.choices)} onChange={(v) => setPref("EarendelInterfaceScale", v)} />
      </Row>
      <Row item="chatText">
        <Select label={t("Chat text")} value={usePref("EarendelChatTextSize")} options={percent(PREFS.EarendelChatTextSize.choices)} onChange={(v) => setPref("EarendelChatTextSize", v)} />
      </Row>
      <Row item="lineSpacing">
        <Segmented
          label={t("Chat line spacing")}
          value={usePref("EarendelLineSpacing")}
          options={[{ id: "tight", label: t("Compact") }, { id: "normal", label: t("Normal") }, { id: "airy", label: t("Airy") }]}
          onChange={(v) => setPref("EarendelLineSpacing", v)}
        />
      </Row>
    </Group>
  );
}

function Code() {
  const t = useT();
  return (
    <Group>
      <Row item="codeFont">
        <Select label={t("Code font")} value={usePref("EarendelCodeFont")} options={(Object.keys(CODE_FONTS) as (keyof typeof CODE_FONTS)[]).map((id) => ({ id, label: CODE_FONTS[id].name }))} onChange={(v) => setPref("EarendelCodeFont", v)} />
      </Row>
      <Row item="codeSize">
        <Select label={t("Code size")} value={usePref("EarendelCodeSize")} options={PREFS.EarendelCodeSize.choices.map((v) => ({ id: v, label: `${v} pt` }))} onChange={(v) => setPref("EarendelCodeSize", v)} />
      </Row>
    </Group>
  );
}

function Density() {
  const t = useT();
  return (
    <Group>
      <Row item="density">
        <Segmented label={t("Density")} value={usePref("EarendelDensity")} options={[{ id: "comfortable", label: t("Comfortable") }, { id: "compact", label: t("Compact") }]} onChange={(v) => setPref("EarendelDensity", v)} />
      </Row>
    </Group>
  );
}

function Chat() {
  const t = useT();
  const tools = useStore((s) => s.settings?.tool_calls ?? "technical");
  return (
    <Group>
      <Row item="composerStyle">
        <Segmented label={t("Project selector position")} value={usePref("EarendelComposerStyle")} options={[{ id: "claude", label: t("Below") }, { id: "codex", label: t("Above") }]} onChange={(v) => setPref("EarendelComposerStyle", v)} />
      </Row>
      <Row item="chatWidth">
        <Segmented label={t("Message width")} value={usePref("EarendelChatWidth")} options={[{ id: "narrow", label: t("Narrow") }, { id: "medium", label: t("Medium width") }, { id: "full", label: t("Full") }]} onChange={(v) => setPref("EarendelChatWidth", v)} />
      </Row>
      <Row item="transcriptView">
        <Segmented
          label={t("Transcript view")}
          value={usePref("EarendelTranscriptView")}
          options={[{ id: "normal", label: t("Normal") }, { id: "reasoning", label: t("Reasoning") }, { id: "detailed", label: t("Detailed") }]}
          onChange={(v) => setPref("EarendelTranscriptView", v)}
        />
      </Row>
      <Row item="reasoningOpen">
        <Switch label={t("Show reasoning open")} checked={usePref("EarendelReasoningOpen")} onChange={(v) => setPref("EarendelReasoningOpen", v)} />
      </Row>
      <Row item="toolView">
        <Segmented
          label={t("Tool calls")}
          value={tools === "technical" ? "technical" : "simple"}
          options={[{ id: "technical", label: t("Technical") }, { id: "simple", label: t("Product") }]}
          onChange={(v) => void saveSettings({ tool_calls: v })}
        />
      </Row>
      <Row item="diffView">
        <Segmented label={t("File diffs")} value={usePref("EarendelDiffView")} options={[{ id: "open", label: t("Expanded") }, { id: "closed", label: t("Collapsed") }, { id: "hidden", label: t("Hidden") }]} onChange={(v) => setPref("EarendelDiffView", v)} />
      </Row>
    </Group>
  );
}

function Motion() {
  const t = useT();
  return (
    <Group>
      <Row item="reduceMotion">
        <Switch label={t("Reduce animations")} checked={usePref("EarendelReduceMotion")} onChange={(v) => setPref("EarendelReduceMotion", v)} />
      </Row>
    </Group>
  );
}

const LAYOUT_TEXT: Record<Layout, { name: string; about: string }> = {
  simple: { name: msg("Simple"), about: msg("Sessions and chat, to talk with Arc.") },
  develop: { name: msg("Develop"), about: msg("Sessions, chat, the panel on the right and the terminal at the bottom, full width.") },
  focus: { name: msg("Focus"), about: msg("Only the chat; sessions open again from the bar.") },
};

function Window() {
  const t = useT();
  const now = currentLayout(usePrefs((s) => s.values));
  return (
    <Group>
      <Row
        item="layoutPreset"
        below={
          <div role="radiogroup" aria-label={t("Window layout")} className="grid grid-cols-3 gap-2">
            {LAYOUTS.map((l) => (
              <button
                key={l}
                type="button"
                role="radio"
                aria-checked={now === l}
                onClick={() => applyLayout(l)}
                className={cx("flex flex-col justify-start rounded-lg border p-2 text-left focus-visible:outline-2 focus-visible:outline-accent", now === l ? "border-accent ring-1 ring-accent" : "border-edge")}
              >
                <LayoutSketch layout={l} />
                <div className="mt-1.5 text-[12.5px] font-medium">{t(LAYOUT_TEXT[l].name)}</div>
                <div className="text-[11.5px] leading-snug text-muted">{t(LAYOUT_TEXT[l].about)}</div>
              </button>
            ))}
          </div>
        }
      />
    </Group>
  );
}

/** A small drawing of the window's zones for one layout. */
function LayoutSketch({ layout }: { layout: Layout }) {
  return (
    <div className="flex h-16 overflow-hidden rounded border border-line bg-bg">
      {layout !== "focus" && <div className="w-1/5 bg-panel" />}
      <div className="flex flex-1 flex-col">
        <div className="flex flex-1">
          <div className="flex-1 space-y-1 p-1.5">
            <div className="h-1 w-3/4 rounded bg-faint/50" />
            <div className="h-1 w-1/2 rounded bg-accent/60" />
          </div>
          {layout === "develop" && <div className="w-1/3 border-l border-line bg-panel" />}
        </div>
        {layout === "develop" && <div className="h-1/4 border-t border-line bg-ink/80" />}
      </div>
    </div>
  );
}

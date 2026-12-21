import { PaletteOrb } from "@/ui/ThemeOrb";
import { useState } from "react";
import { Check, Pipette } from "lucide-react";
import { RadioGroup } from "radix-ui";
import { useT, msg } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { cx, Segmented, Select, Switch } from "@/kit";
import { Group, Page, Row } from "../controls";
import { applyLayout, currentLayout, LAYOUTS, type Layout } from "../layout";
import { ACCENTS, CODE_FONTS, contrast, hex, isHexColor, resolveAccent, THEMES, UI_FONTS, type Accent, type Theme } from "../look";
import { PREFS, setCustomAccent, setPref, usePref, usePrefs } from "../prefs";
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
  const theme = usePref("EarendelTheme");
  const high = usePref("EarendelHighContrast");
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
      <Row item="highContrast">
        <Switch label={t("High contrast")} checked={high} onChange={(v) => setPref("EarendelHighContrast", v)} />
      </Row>
      <Row item="accent" below={<AccentChoices theme={theme} dark={dark} />} />
      <Row
        item="palette"
        below={
          <RadioGroup.Root
            aria-label={t("Theme")}
            value={theme}
            onValueChange={(id) => setPref("EarendelTheme", id as Theme)}
            className="@container grid grid-cols-12 gap-2"
          >
            {(Object.keys(THEMES) as Theme[]).map((id, i, all) => {
              const c = THEMES[id][dark ? "dark" : "light"];
              const chosen = id === theme;
              return (
                <RadioGroup.Item
                  key={id}
                  value={id}
                  data-palette={id}
                  title={`${t(THEMES[id].about)} ${THEMES[id].licence}`}
                  className={cx(
                    "col-span-12 overflow-hidden rounded-lg border text-left transition-colors hover:border-accent focus-visible:outline-2 focus-visible:outline-accent",
                    i !== 0 && "@3xs:col-span-6",
                    i >= all.length - 4 ? "@md:col-span-3" : "@md:col-span-4",
                    chosen ? "border-accent ring-1 ring-accent" : "border-edge",
                  )}
                >
                  <div data-palette-preview="" className="flex h-12" style={{ background: hex(c.page) }}>
                    <div className="w-1/4" style={{ background: hex(c.side) }} />
                    {(id === "helix" || id === "caldera") && <PaletteOrb palette={id} />}
                    <div className="flex flex-1 flex-col justify-center gap-1 px-2">
                      <div className="h-1.5 w-3/4 rounded" style={{ background: hex(c.text), opacity: 0.8 }} />
                      <div className="h-1.5 w-1/2 rounded" style={{ background: hex(c.accent) }} />
                    </div>
                  </div>
                  <div className="flex items-center justify-between px-2 py-1 text-[12px]">
                    <span className="truncate">{t(THEMES[id].name)}</span>
                    {chosen && <Check size={13} className="shrink-0 text-accent" />}
                  </div>
                </RadioGroup.Item>
              );
            })}
          </RadioGroup.Root>
        }
      />
    </Group>
  );
}

function AccentChoices({ theme, dark }: { theme: Theme; dark: boolean }) {
  const t = useT();
  const accent = usePref("EarendelAccent");
  const color = usePref("EarendelCustomAccent");
  const [draft, setDraft] = useState<string | null>(null);
  const normalize = (value: string) => value.startsWith("#") ? value : "#" + value;
  const invalid = draft !== null && !isHexColor(normalize(draft));

  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
      <RadioGroup.Root
        aria-label={t("Accent color")}
        value={accent}
        onValueChange={(id) => setPref("EarendelAccent", id as Accent)}
        className="flex flex-wrap items-center gap-2.5"
      >
        {PREFS.EarendelAccent.choices.map((id) => {
          const chosen = id === accent;
          const custom = id === "custom";
          const raw = custom ? parseInt(color.slice(1), 16) : ACCENTS[id][dark ? "dark" : "light"];
          const shown = resolveAccent(theme, id, dark, color).accent;
          const name = custom ? t("Custom") : t(ACCENTS[id].name);
          const kept = !custom && id !== "earendel" && shown !== raw;
          const swatch = id === "earendel" ? shown : raw;
          return (
            <RadioGroup.Item
              key={id}
              value={id}
              aria-label={name}
              title={kept ? t("{name}: not readable on this theme, the theme’s own accent stays.", { name }) : name}
              className="group flex items-center gap-2 rounded-full text-[12.5px] focus-visible:outline-2 focus-visible:outline-accent"
            >
              <span
                className={cx(
                  "grid size-6 place-items-center rounded-full border border-edge transition-shadow group-hover:ring-1 group-hover:ring-ink",
                  chosen && "ring-2 ring-ink ring-offset-2 ring-offset-raised",
                )}
                style={{ background: hex(swatch), color: contrast(swatch, 0) >= 4.5 ? "#000" : "#fff" }}
              >
                {chosen && <Check size={14} strokeWidth={2.5} />}
              </span>
              {custom && name}
            </RadioGroup.Item>
          );
        })}
      </RadioGroup.Root>
      <div className={cx("flex items-center rounded-lg border bg-bg focus-within:ring-1 focus-within:ring-accent", invalid ? "border-bad" : "border-edge")}>
        <label className="relative grid size-8 cursor-pointer place-items-center rounded-l-lg border-r border-edge text-muted hover:bg-panel hover:text-ink focus-within:text-accent" title={t("Choose a custom accent")}>
          <Pipette size={15} />
          <input
            type="color"
            aria-label={t("Choose a custom accent")}
            className="absolute inset-0 size-full cursor-pointer opacity-0"
            value={color}
            onChange={(e) => {
              setDraft(null);
              setCustomAccent(e.currentTarget.value);
            }}
          />
        </label>
        <input
          aria-label={t("Hex color")}
          aria-invalid={invalid}
          title={t("Enter six hexadecimal digits.")}
          className="h-8 w-[5.5rem] rounded-r-lg bg-transparent px-2 font-mono text-[13px] uppercase aria-invalid:text-bad"
          value={draft ?? color}
          spellCheck={false}
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => {
            setDraft(e.currentTarget.value);
            setCustomAccent(normalize(e.currentTarget.value));
          }}
          onBlur={() => setDraft(null)}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
          }}
        />
      </div>
    </div>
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

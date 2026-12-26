import { useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { ArrowLeft, ArrowUpRight, BookOpen, Check, ChevronLeft, ChevronRight, CircleCheck, Cloud, Copy, Feather, Layers, Monitor, Search, Sparkles, Users, X } from "lucide-react";
import type { ModelChoice } from "@/contract";
import { useLang, useT } from "@/i18n/i18n";
import { Button, cx, IconButton } from "@/kit";
import { modelShort, SLOT } from "./modelLabel";
import { copyText } from "./common";
import { examples, type ExampleMode } from "./tryArcExamples";
import { ExampleCover } from "./ExampleCover";

export const OPEN_EXAMPLES = "earendel:try-arc";

type Props = {
  models: ModelChoice[];
  selected?: ModelChoice;
  idle: boolean;
  onClose: () => void;
  onUse: (model: string, prompt: string) => void;
};

const levels = ["light", "medium", "heavy"] as const;
const modes: ExampleMode[] = [...levels, "team", "cloud"];
const library = modes.flatMap(mode => examples[mode].map(example => ({ mode, ...example })));
const icons = { light: Feather, medium: Layers, heavy: Sparkles, team: Users, cloud: Cloud };
const normalized = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().trim();

export function TryArc({ models, selected, idle, onClose, onUse }: Props) {
  const t = useT();
  const lang = useLang();
  const local = models.filter(m => !m.cloud && !m.base && levels.some(level => level === m.slot));
  const [mode, setMode] = useState<ExampleMode>("light");
  const [query, setQuery] = useState("");
  const [page, setPage] = useState<number | null>(null);
  const [copy, setCopy] = useState<{id: string; ok: boolean} | null>(null);
  const back = useRef<HTMLButtonElement>(null);
  const cards = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const scroll = useRef(0);

  const names: Record<ExampleMode, string> = { light: "Light", medium: "Medium", heavy: "Heavy", team: t("Local agents"), cloud: t("Cloud delegation") };
  const headings: Record<ExampleMode, string> = {
    light: t("Quick projects and useful files"),
    medium: t("Interactive tools"),
    heavy: t("Games and simulations"),
    team: t("Projects for a team on this Mac"),
    cloud: t("Astra builds with Codex, Claude Code reviews"),
  };
  const filter = normalized(query);
  const list = library.filter(e => filter
    ? normalized([...Object.values(e.title), ...Object.values(e.summary), names[e.mode], ...Object.values(e.prompt)].join(" ")).includes(filter)
    : e.mode === mode);
  const example = page === null ? null : list[page];
  const active = example?.mode ?? mode;
  const model = active === "team" || active === "cloud"
    ? local.find(m => m.id === selected?.id && m.available) ?? local.find(m => m.slot === "light" && m.available) ?? local.find(m => m.available)
    : local.find(m => m.slot === active);
  const canUse = idle && model?.available && !model.downloading;
  const level = SLOT[model?.slot ?? active];
  const clipboard = copy?.id === example?.id ? copy : null;

  function browse(value: string) {
    setQuery(value);
    if (cards.current) cards.current.scrollTop = 0;
  }
  function preview(i: number) {
    scroll.current = cards.current?.scrollTop ?? 0;
    setPage(i);
    setCopy(null);
    requestAnimationFrame(() => back.current?.focus());
  }
  function returnToGallery() {
    const index = page;
    setPage(null);
    requestAnimationFrame(() => {
      if (!cards.current || index === null) return;
      cards.current.scrollTop = scroll.current;
      cards.current.querySelectorAll("button")[index]?.focus();
    });
  }

  function option(id: ExampleMode) {
    const Icon = icons[id];
    const m = local.find(m => m.slot === id);
    const sub = id === "team" ? t("One model on this Mac") : id === "cloud" ? "Codex + Claude Code" : m ? modelShort(m) : t("Unavailable");
    const chosen = !filter && mode === id;
    return (
      <button key={id} type="button" aria-label={names[id]} aria-pressed={chosen} title={sub}
        onClick={() => { setMode(id); browse(""); }}
        className={cx("focus-ring flex min-w-0 items-center gap-2 rounded-lg px-2.5 py-2 text-left transition-colors @2xl:gap-3 @2xl:py-2.5",
          chosen ? "bg-accent-soft text-ink" : "text-muted hover:bg-bg hover:text-ink")}>
        <Icon size={17} className={cx("shrink-0",chosen && "text-accent")} aria-hidden />
        <span className="min-w-0">
          <span className="block text-[13px] font-medium">{names[id]}</span>
          <span className="mt-0.5 hidden truncate text-[11.5px] text-muted @2xl:block">{sub}</span>
        </span>
      </button>
    );
  }
  const lookup = t("Search {n} examples", {n:library.length});

  return (
    <Dialog.Root open onOpenChange={open => { if (!open) onClose(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-black/35" />
        <Dialog.Content className="@container fixed top-1/2 left-1/2 z-[41] flex -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-dialog border border-line bg-raised shadow-pop outline-none"
          style={{ width:"min(932px, calc(94vw / var(--ui-scale, 1)))",height:"min(550px, calc(88vh / var(--ui-scale, 1)))" }}
          onOpenAutoFocus={e => { e.preventDefault(); search.current?.focus(); }}
          onEscapeKeyDown={e => { if (example) { e.preventDefault(); returnToGallery(); } }}>
          <div className="flex shrink-0 items-center gap-3 border-b border-line px-4 py-3.5 @lg:px-6">
            {example && <button type="button" ref={back} className="focus-ring rounded-md p-1 text-muted hover:bg-panel hover:text-ink"
              aria-label={t("Back to examples")} onClick={returnToGallery}><ArrowLeft size={18}/></button>}
            <Dialog.Title className="mr-auto flex items-center gap-2.5 text-[17px] font-semibold tracking-tight">
              {!example && <BookOpen size={20} className="hidden text-accent @lg:block" aria-hidden/>}
              {t("Try with Arc")}
            </Dialog.Title>
            <Dialog.Description className="sr-only">{t("Choose an example to edit before sending. The draft uses the indicated model with web search off.")}</Dialog.Description>
            {example && page !== null ? (
              <div className="flex items-center gap-1">
                <IconButton label={t("Previous example")} disabled={page === 0} onClick={() => setPage(page-1)}><ChevronLeft size={16}/></IconButton>
                <span className="text-[12px] text-muted tabular-nums">{page+1} / {list.length}</span>
                <IconButton label={t("Next example")} disabled={page+1 >= list.length} onClick={() => setPage(page+1)}><ChevronRight size={16}/></IconButton>
              </div>
            ) : (
              <div className="flex w-[46%] max-w-64 items-center gap-2 rounded-lg bg-panel px-2.5 text-muted ring-1 ring-edge focus-within:ring-accent/70">
                <Search size={15} className="shrink-0" aria-hidden />
                <input ref={search} type="search" autoComplete="off" spellCheck={false} aria-label={lookup} placeholder={lookup}
                  className="h-8 min-w-0 flex-1 bg-transparent text-[13px] text-ink outline-none placeholder:text-muted [&::-webkit-search-cancel-button]:hidden"
                  value={query} onChange={e => browse(e.target.value)} />
                {query && <button type="button" aria-label={t("Clear search")} onClick={() => { browse(""); search.current?.focus(); }} className="focus-ring rounded-full hover:text-ink"><X size={14}/></button>}
              </div>
            )}
            <IconButton label={t("Close")} onClick={onClose}><X size={18}/></IconButton>
          </div>
          {!example ? (
            <div className="flex min-h-0 flex-1 flex-col @2xl:flex-row">
              <nav aria-label={t("Choose a prompt")} className="flex shrink-0 flex-wrap gap-0.5 overflow-y-auto border-b border-line bg-panel p-2 @2xl:w-56 @2xl:flex-col @2xl:flex-nowrap @2xl:gap-1 @2xl:border-r @2xl:border-b-0 @2xl:p-3">
                <h3 className="mt-2 mb-1 hidden px-3 text-[12px] font-semibold text-muted @2xl:block">{t("On this Mac")}</h3>
                {levels.map(option)}
                <h3 className="mt-5 mb-1 hidden px-3 text-[12px] font-semibold text-muted @2xl:block">{t("With delegation")}</h3>
                {option("team")}{option("cloud")}
              </nav>
              <div className="min-w-0 flex-1 overflow-y-auto p-4 @lg:p-6" ref={cards}>
                {list.length === 0 ? <div role="status" className="flex h-full flex-col items-center justify-center gap-3 text-muted">
                  <Search size={24} aria-hidden/><p>{t("No results")}</p>
                  <Button size="sm" onClick={() => { browse(""); search.current?.focus(); }}>{t("Clear search")}</Button>
                </div> : (
                  <div key={mode}>
                    <h3 className="mb-4 text-[17px] leading-snug font-semibold tracking-tight">{filter ? t("Matching examples") : headings[mode]}</h3>
                    <div role="group" aria-label={filter ? lookup : names[mode]}
                      className="grid animate-fade-in grid-cols-2 gap-x-4 gap-y-5 @xl:grid-cols-3 @2xl:grid-cols-2 @3xl:grid-cols-3 @3xl:gap-x-5 @3xl:gap-y-6">
                      {list.map((e,i) => (
                        <button key={e.id} type="button" aria-label={e.title[lang]} aria-describedby={"summary-"+e.id}
                          onClick={() => preview(i)}
                          className="focus-ring group flex min-w-0 flex-col items-stretch rounded-lg text-left outline-offset-4">
                          <div className="relative overflow-hidden rounded-lg">
                            <ExampleCover id={e.id}/>
                            <span className="absolute top-2 right-2 rounded-full bg-black/55 p-1 text-white opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100"><ArrowUpRight size={15}/></span>
                          </div>
                          <span className="mt-2.5 text-[14px] leading-snug font-semibold tracking-tight text-ink group-hover:text-accent">{e.title[lang]}</span>
                          <span className="mt-1 text-[12.5px] leading-snug text-muted" id={"summary-"+e.id}>
                            {filter && <strong className="font-medium text-ink">{names[e.mode]} · </strong>}{e.summary[lang]}
                          </span>
                        </button>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            </div>
          ) : (<>
            <div key={example.id} className="min-h-0 flex-1 animate-fade-in overflow-y-auto">
              <div className="grid gap-5 p-5 @2xl:grid-cols-[32%_minmax(0,1fr)] @2xl:gap-x-8 @2xl:gap-y-4 @2xl:px-7 @2xl:py-5">
                <div>
                  <div className="mb-3 hidden overflow-hidden rounded-lg @2xl:block"><ExampleCover id={example.id}/></div>
                  <p className="text-[12px] font-medium text-accent">{names[active]}</p>
                  <h3 aria-live="polite" className="mt-1.5 text-[22px] leading-tight font-semibold tracking-tight">{example.title[lang]}</h3>
                  <p className="mt-2 text-[13px] leading-snug text-muted">{example.summary[lang]}</p>
                </div>
                <div className="space-y-4 text-[13px] leading-relaxed @2xl:col-start-2 @2xl:row-span-2 @2xl:row-start-1">
                  <div className="space-y-2">
                    <p className="flex items-center gap-2 font-medium"><Monitor size={15} className="shrink-0 text-muted" aria-hidden/>{model ? t("Arc on this Mac · {model}",{model:modelShort(model)}) : t("No local model available")}</p>
                    {active === "team" && <p className="text-muted">{t("Arc can assign parts to local agents using the same model. Check Agents to see who worked.")}</p>}
                    {active === "cloud" && <p className="text-muted">{t("Sign in to Codex and Claude Code and set Terminal to Open. Arc asks before sharing the task and project files. You decide whether to apply the changes.")}</p>}
                    {example.blender && <p className="text-warn">{t("Enable Blender in Connectors. To use an existing scene, connect it first.")}</p>}
                  </div>
                  <p className="border-t border-line pt-4 text-[14px] leading-relaxed whitespace-pre-line select-text">{example.prompt[lang]}</p>
                </div>
                <div className="flex items-start gap-2 border-t border-line pt-3 text-[13px] leading-snug text-muted @2xl:col-start-1 @2xl:row-start-2 @2xl:self-end">
                  <CircleCheck size={16} className="mt-0.5 shrink-0 text-accent" aria-hidden/>
                  <div><h4 className="font-semibold text-ink">{t("What to check")}</h4><p>{example.check[lang]}</p></div>
                </div>
              </div>
            </div>
            <div className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-line px-5 py-3 @2xl:px-7 @2xl:py-4">
              {!canUse ? <p role="status" className="mr-auto text-[12.5px] text-warn @2xl:max-w-[50%]">
                {!idle ? t("Your draft is safe. Copy the example or open an empty chat.") : t("This model is unavailable. Choose another level or check Settings → Models.")}
              </p> : <p className="mr-auto text-[12.5px] text-muted">{t("Edit before sending · Web search off")}</p>}
              {clipboard && !clipboard.ok && <span role="alert" className="text-warn">{t("Select the text to copy it manually.")}</span>}
              <Button variant="quiet" onClick={async () => setCopy({id:example.id,ok:await copyText(example.prompt[lang])})}>
                {clipboard?.ok ? <Check size={14}/> : <Copy size={14}/>}{clipboard?.ok ? t("Copied") : t("Copy prompt")}
              </Button>
              <Button variant="primary" disabled={!canUse}
                onClick={() => { if (canUse && model) onUse(model.id,example.prompt[lang]); }}>
                {level ? t("Draft with {level}", {level}) : t("Prepare draft")}
              </Button>
            </div>
          </>)}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

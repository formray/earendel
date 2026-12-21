import { useState, type ReactNode } from "react";
import { ArrowDownCircle, ArrowUpDown, Check, ChevronDown, ChevronRight, Search } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, ConfirmDialog, cx, Menu, MenuItem, Notice, Tabs } from "@/kit";
import { HostMissing } from "./controls";
import { LevelCards } from "./LevelCards";
import { LibraryGroup, type RowState } from "./LibraryTable";
import { FindModels } from "./FindModels";
import { downloading, FILTERS, filterLibrary, installed, loaded, offerState, ORDERS, selected, sortLibrary, type Filter, type Order } from "./library";
import { ThisMac } from "./ThisMac";
import { ExternalFolder } from "./ExternalFolder";
import { size } from "./units";
import { useModelLibrary } from "./useModelLibrary";

// Models › On the Mac › the model library (LocalModelLibrary.swift): the three levels, the downloads in
// progress, This Mac, then every model the engine knows, filtered, sorted and searched, grouped by level.

const LEVELS = ["Light", "Medium", "Heavy"];

export function ModelLibrary({ afterLevels, discover }: { afterLevels?: ReactNode; discover?: boolean } = {}) {
  const t = useT();
  const lib = useModelLibrary();
  if (lib.missing) return <HostMissing what={t("The model library")} />;
  // Keep the host reads, transfer polling and file inspection queue alive while
  // switching between the two views. The Mac filters belong to the library alone.
  return (
    <div className="space-y-4">
      {!discover && <LocalModels lib={lib} afterLevels={afterLevels} />}
      <FindModels discover={discover} catalog={discover ? lib.models : undefined} machine={lib.machine} onChanged={lib.reload} />
      {lib.ask && <ConfirmDialog title={lib.ask.title} text={lib.ask.text} action={lib.ask.action} danger={lib.ask.danger} onConfirm={lib.ask.then} onClose={lib.closeAsk} />}
    </div>
  );
}

function LocalModels({ lib, afterLevels }: { lib: ReturnType<typeof useModelLibrary>; afterLevels?: ReactNode }) {
  const t = useT();
  const lang = useLang();
  const [role, setRole] = useState<string>();
  const [filter, setFilter] = useState<Filter>("all");
  const [order, setOrder] = useState<Order>("recommended");
  const [query, setQuery] = useState("");
  const state: RowState = { selected: selected(lib.models, lib.levels, lib.machine), onDisk: installed(lib.models), inMemory: loaded(lib.models, lib.levels) };
  const ofRole = lib.models.filter((m) => !role || m.role === role);
  const shown = sortLibrary(filterLibrary(lib.models, { role, query, filter, onDisk: state.onDisk }), order, lang);
  const transfers = lib.models.filter((m) => downloading(m.offer));
  return (
    <>
      <LevelCards levels={lib.levels} models={lib.models} selected={state.selected} machine={lib.machine} active={role} onActive={setRole} actions={lib.actions} />
      {afterLevels}
      {lib.say && <p className={cx("text-[12.5px]", lib.say.problem ? "text-warn" : "text-ok")}>{lib.say.text}</p>}
      {transfers.length > 0 && filter !== "downloads" && (
        <button
          type="button"
          onClick={() => {
            setRole(undefined);
            setQuery("");
            setFilter("downloads");
          }}
          className="focus-ring flex w-full items-center gap-3 rounded-lg bg-accent-soft/50 p-2.5 text-left text-[12.5px]"
        >
          <ArrowDownCircle size={15} className="shrink-0 text-accent" aria-hidden />
          <span className="min-w-0 flex-1">
            {transfers.map((m) => (
              <span key={m.id} className="block">
                {m.name} · {offerState(m.offer!, lib.machine, lang)}
                <span className="block text-[11.5px] text-muted tabular-nums">
                  {size(m.offer!.download!.done, lang)} / {size(m.offer!.download!.total, lang)}
                </span>
              </span>
            ))}
          </span>
          <ChevronRight size={14} className="text-muted" aria-hidden />
        </button>
      )}
      <ThisMac machine={lib.machine} />
      {lib.external && <ExternalFolder external={lib.external} onChange={(p) => void lib.actions.setExternal(p)} />}
      <div className="h-px bg-line" />
      <div className="flex items-end justify-between gap-3">
        <div>
          <h2 className="text-[18px] font-bold">{role ? `${t("Library")} · ${role}` : t("Model library")}</h2>
          <p className="text-[12.5px] text-muted">
            {t("{n} models · {d} on disk · {m} in memory", { n: ofRole.length, d: ofRole.filter((m) => state.onDisk.has(m.id)).length, m: ofRole.filter((m) => state.inMemory.has(m.id)).length })}
          </p>
        </div>
        {role && (
          <Button size="sm" onClick={() => setRole(undefined)}>
            {t("Show all roles")}
          </Button>
        )}
      </div>
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex-1 whitespace-nowrap">
          <Tabs value={filter} options={FILTERS.map((f) => ({ id: f.id, label: t(f.label) }))} onChange={setFilter} label={t("Library filter")} />
        </div>
        <Menu
          align="end"
          label={t("Sort")}
          trigger={
            <Button size="sm" aria-label={`${t("Sort")}: ${t(ORDERS.find((o) => o.id === order)!.label)}`}>
              <ArrowUpDown size={13} aria-hidden />
              {t("Sort")}
              <ChevronDown size={12} aria-hidden />
            </Button>
          }
        >
          {ORDERS.map((o) => (
            <MenuItem key={o.id} onSelect={() => setOrder(o.id)}>
              <Check size={13} className={o.id === order ? "" : "invisible"} aria-hidden />
              {t(o.label)}
            </MenuItem>
          ))}
        </Menu>
        <label className="flex h-7 w-40 items-center gap-1.5 rounded-control border border-edge bg-raised px-2 text-[12.5px]">
          <Search size={13} className="text-muted" aria-hidden />
          <input autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("Find a model")} aria-label={t("Find a model")} className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-faint" />
        </label>
      </div>
      {lib.error && <Notice tone="warn">{lib.error}</Notice>}
      {lib.error ? null : shown.length === 0 && !lib.loading ? (
        <p className="flex items-center gap-2 py-5 text-[13px] text-muted">
          {filter === "downloads" ? <ArrowDownCircle size={14} aria-hidden /> : <Search size={14} aria-hidden />}
          {t(filter === "downloads" && !query ? "No downloads in progress" : "No matching models")}
        </p>
      ) : (
        LEVELS.map((level) => {
          const members = shown.filter((m) => m.role === level);
          return members.length ? <LibraryGroup key={level} role={level} models={members} titled={!role} state={state} actions={lib.actions} external={!!lib.external?.connected} /> : null;
        })
      )}
    </>
  );
}

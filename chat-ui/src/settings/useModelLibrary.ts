import { useEffect, useEffectEvent, useState } from "react";
import { translate, useLang } from "@/i18n/i18n";
import { refreshModels } from "@/state/store";
import type { Say } from "./controls";
import { levels as levelCards, parseDownloads, STATUS_PATH } from "./downloads";
import { hostSend, num, obj, useHostRead } from "./host";
import { assignment, CATALOG_PATH, downloading, joinLibrary, levelChangeText, levelName, parseCatalog, target, type LibraryModel, type Offer, type Role } from "./library";
import { MACHINE_PATH, parseMachine } from "./machine";
import { levelUseFailure } from "./modelSearch";
import { gb, size } from "./units";

// What Models › On the Mac does with the engine's models (SettingsWindow.swift `modelsPage`): reads the
// catalog, This Mac and the levels, follows downloads every 2 s, and runs each action, asking first where
// today's app asks. Every write is a host route; a refusal is said on the model's row.

export type Ask = { title: string; text: string; action: string; danger?: boolean; then: () => void };
type Note = { text: string; problem: boolean };

/** Models downloaded with «Download and use as», and the level each goes to once verified (outlives the page, like the window). */
const useAfter = new Map<string, Role>();
const keep = (v: unknown) => v;

export function useModelLibrary() {
  const lang = useLang();
  const t = (text: string, vars?: Record<string, string | number>) => translate(lang, text, vars);
  const [busy, setBusy] = useState(false);
  const poll = { on: busy, every: 2000 };
  const catalog = useHostRead(CATALOG_PATH, parseCatalog, poll);
  const machineRead = useHostRead(MACHINE_PATH, parseMachine);
  const status = useHostRead(STATUS_PATH, keep, poll);
  const [notes, setNotes] = useState<Record<string, Note>>({});
  const [say, setSay] = useState<Say>(null);
  const [ask, setAsk] = useState<Ask | null>(null);

  const offers = catalog.data?.offers ?? [];
  const machine = machineRead.data ?? null;
  const downloads = parseDownloads(status.data, lang);
  const levels = levelCards(downloads, lang);
  const models = joinLibrary(catalog.data?.choices ?? [], offers, notes);
  const following = offers.some(downloading) || (downloads?.models.some((m) => m.state === "downloading" || m.state === "queued") ?? false);
  if (following !== busy) setBusy(following);

  const reload = () => {
    catalog.reload();
    machineRead.reload();
    status.reload();
  };
  const note = (file: string, text: string, problem = false) => setNotes((n) => ({ ...n, [file]: { text, problem } }));

  /** «Use as» / «Use for»: the engine checks the file and its fit, saves it and changes the level when it is free. */
  const assignLevel = (offer: Offer, role: Role) => {
    const body = assignment(offer, role);
    if (!body) return;
    void hostSend("POST", "/models/use", body).then((r) => {
      if (r.ok) {
        note(offer.file, levelChangeText(r.value, levelName(role), offer.name, lang));
        void refreshModels();
        reload();
      } else {
        note(offer.file, levelUseFailure(r, lang), true);
        // No reply at all: the engine may still have saved the choice, so the page reads it again.
        if (r.status === 0) reload();
      }
    });
  };

  // A model downloaded with «Download and use as»: its level changes once it is verified, once.
  const followDownloads = useEffectEvent((list: Offer[]) => {
    for (const offer of list) {
      const role = useAfter.get(offer.file);
      if (role && offer.installed) {
        useAfter.delete(offer.file);
        assignLevel(offer, role);
      }
      if (offer.download?.state === "failed" || offer.download?.state === "cancelled") useAfter.delete(offer.file);
    }
  });
  useEffect(() => followDownloads(catalog.data?.offers ?? []), [catalog.data]);

  const reset = async (role: Role) => {
    const r = await hostSend("POST", "/models/use", { role, reset: true });
    if (r.ok) {
      setNotes((n) => Object.fromEntries(Object.entries(n).filter(([file]) => offers.find((o) => o.file === file)?.role !== role)));
      void refreshModels();
    }
    setSay(r.ok ? { text: levelChangeText(r.value, levelName(role), undefined, lang) } : { text: t("Not saved: try again."), problem: true });
    reload();
  };

  const startDownload = async (offer: Offer, external = false) => {
    const r = await hostSend("POST", "/models/download", external ? { file: offer.file, external: true } : { file: offer.file });
    if (r.ok) return reload();
    useAfter.delete(offer.file);
    note(offer.file, t("Not started: {why}", { why: r.reason }), true);
  };

  /** «Use as»: a file on the Mac goes to its level at once; Arc's own goes back; any other is downloaded first, asked. */
  const select = (m: LibraryModel) => {
    const offer = m.offer;
    if (!offer || downloading(offer)) return;
    if (offer.installed) return assignLevel(offer, target(offer));
    if (offer.arcLevel) return void reset(offer.arcLevel);
    setAsk({
      title: t("Download {name}?", { name: offer.name }),
      text: t("{size} from Hugging Face, checked against their SHA-256 fingerprint. Once downloaded, Arc {level} uses this model.", { size: gb(offer.size / 1e9, lang), level: levelName(target(offer)) }),
      action: t("Download and use"),
      then: () => {
        useAfter.set(offer.file, target(offer));
        void startDownload(offer);
      },
    });
  };

  /** «Download», or «Download to external disk» into the external models folder. */
  const download = (m: LibraryModel, external = false) => {
    const offer = m.offer;
    if (!offer || downloading(offer)) return;
    const where = external ? ` · ${t("to the external disk")}` : "";
    setAsk({ title: t("Download {name}?", { name: offer.name }), text: `${size(offer.size, lang)} · Hugging Face${where}`, action: t("Download"), then: () => void startDownload(offer, external) });
  };

  /** Settings › Models › External models folder: a folder chosen with the Mac's panel, or `null` to remove it. */
  const setExternal = async (path: string | null) => {
    const r = await hostSend("POST", "/models/external", { path });
    setSay(r.ok ? null : { text: t("Not saved: {why}", { why: r.reason }), problem: true });
    reload();
  };

  const cancel = async (m: LibraryModel) => {
    useAfter.delete(m.id);
    await hostSend("POST", "/models/download/cancel", { file: m.id });
    reload();
  };

  /** «Remove from the Mac»: never Arc's own files; a level using it goes back to Arc's model first. */
  const remove = (m: LibraryModel) => {
    const offer = m.offer;
    const path = offer?.path;
    if (!offer || offer.arcLevel || !path) return;
    const role = Object.entries(machine?.changed ?? {}).find(([, p]) => p === path)?.[0];
    const level = role ? levelName(role) : undefined;
    const freed = gb(offer.size / 1e9, lang);
    setAsk({
      title: t("Remove {name}?", { name: offer.name }),
      text: t("This frees {gb} on disk. You can download it again whenever you want.", { gb: freed }) + (level ? t(" Arc {level} is using it: first go back to Arc’s model and, if it is working, the removal waits for it to finish.", { level }) : ""),
      action: t("Remove"),
      danger: true,
      then: async () => {
        const r = await hostSend("POST", "/models/remove", { gguf: path });
        if (!r.ok) note(offer.file, t("Not removed: {why}", { why: r.reason }), true);
        else if (obj(r.value).waiting === true) note(offer.file, t("It is removed as soon as the current job finishes; meanwhile Arc {level} goes back to Arc’s model.", { level: level ?? "" }));
        else {
          const bytes = num(obj(r.value).freed_bytes);
          note(offer.file, t("Removed: {gb} freed.", { gb: bytes === undefined ? freed : gb(bytes / 1e9, lang) }));
        }
        reload();
      },
    });
  };

  const assign = (m: LibraryModel, role: Role) => m.offer && assignLevel(m.offer, role);

  /** «Download and set up» on a level's card: the engine resumes its downloads, then starts this level's. */
  const configure = async (role: Role) => {
    const resumed = await hostSend("POST", "/downloads/resume");
    const r = await hostSend("POST", "/models/download", { role });
    const failed = !r.ok ? r : !resumed.ok ? resumed : null;
    if (failed) setSay({ text: failed.status === 0 ? t("The engine did not answer: the download did not start. Try again shortly.") : t("Not downloaded: {why}", { why: failed.reason }), problem: true });
    if (r.ok) void refreshModels();
    reload();
  };

  return {
    missing: catalog.missing,
    error: catalog.error,
    loading: catalog.loading,
    models,
    levels,
    machine,
    previewPrivate: !!catalog.data?.previewPrivate,
    external: catalog.data?.external ?? null,
    say,
    ask,
    closeAsk: () => setAsk(null),
    reload,
    actions: { select, download, cancel, remove, assign, reset, configure, setExternal },
  };
}

export type LibraryActions = ReturnType<typeof useModelLibrary>["actions"];

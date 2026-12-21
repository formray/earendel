import { useEffect, useState } from "react";
import { Archive, Check, Pencil, Trash2 } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { api } from "@/state/store";
import { ApiError } from "@/api/client";
import { Button, ConfirmDialog, Dialog, cx, IconButton, inputClass, List, Notice, Section, Spinner, Switch } from "@/kit";
import { PageFrame } from "@/frame/PageFrame";
import { memoryApi, type GuideVersions, type LearnedItem, type LearnedSkill, type LearnedSkills, type MemoryApi, type MemoryEntry, type MemoryView, type StrategyDraft } from "./api";
import { entryOrigin, excerpt, learnedOrigin, memoryError, skillOrigin } from "./texts";
import { backToChat } from "../route";

type Asking = { kind: "entry"; item: MemoryEntry } | { kind: "learned"; item: LearnedItem };

/** The Memory page: the frame, with Back to the chat, around the one memory panel. */
export function MemoryPage() {
  const t = useT();
  return (
    <PageFrame onBack={backToChat} title={t("Memory")}>
      <MemoryPanel />
    </PageFrame>
  );
}

/**
 * What Arc knows about the person (MemoryPage.swift): the host owns it, this panel draws each view the
 * host answers and sends the person's changes. It has no frame of its own, so the Memory page and
 * Settings › Memory show the same component.
 */
export function MemoryPanel() {
  const t = useT();
  const lang = useLang();
  const [host] = useState(() => memoryApi(api()));
  const [view, setView] = useState<MemoryView | null>(null);
  /** `null` until known; an older host without the route leaves the section out. */
  const [learned, setLearned] = useState<LearnedItem[] | null>(null);
  /** The skills Arc learned (`null`: a host without them). */
  const [skills, setSkills] = useState<LearnedSkills | null>(null);
  const [strategies, setStrategies] = useState<StrategyDraft[]>([]);
  /** The last refusal, worded at draw time so it follows the language. */
  const [failure, setFailure] = useState<{ e: unknown; loading?: boolean } | null>(null);
  const [saving, setSaving] = useState(false);
  const [draft, setDraft] = useState("");
  const [asking, setAsking] = useState<Asking | null>(null);

  useEffect(() => {
    host.view().then(
      (v) => {
        setView(v);
        host.learned().then((l) => setLearned(l.items), () => setLearned(null));
        host.skills().then((known) => {
          setSkills(known);
          if (known.on) host.strategyDrafts().then((page) => setStrategies(page.drafts), (e) => {
            if (!(e instanceof ApiError && e.status === 404)) setFailure({ e });
          });
        }, () => setSkills(null));
      },
      (e) => setFailure({ e, loading: true }),
    );
  }, [host]);

  /** One change: the host's new view drawn, or its reason shown with the view kept. */
  async function change(send: () => Promise<MemoryView>): Promise<boolean> {
    setSaving(true);
    try {
      setView(await send());
      setFailure(null);
      return true;
    } catch (e) {
      setFailure({ e });
      return false;
    } finally {
      setSaving(false);
    }
  }

  async function forget(item: LearnedItem) {
    setSaving(true);
    try {
      setLearned((await host.forget(item.id)).items);
      setFailure(null);
    } catch (e) {
      setFailure({ e });
    } finally {
      setSaving(false);
    }
  }

  const limit = view?.entry_limit ?? 300;
  const text = draft.trim();
  const tooLong = text.length > limit;
  const canAdd = !!view && !saving && text.length > 0 && !tooLong;
  const add = async () => {
    if (canAdd && (await change(() => host.add(text)))) setDraft("");
  };

  return (
    <>
      <p className="mb-5 text-[13.5px] leading-relaxed text-muted">
        {t("What Arc knows about you. Every chat and project uses it. In a chat, “Save to memory that …” adds an entry at once; “remember that …” proposes it here, to be confirmed.")}
      </p>

      <form
        className="mb-2 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <div className="relative min-w-0 flex-1">
          <input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            disabled={!view}
            aria-label={t("New memory entry")}
            placeholder={t("Add something Arc should know about you")}
            className={cx(inputClass, "pr-16", tooLong && "border-bad focus:border-bad")}
          />
          {text.length > 0 && (
            <span className={cx("pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[11.5px] tabular-nums", tooLong ? "text-bad" : "text-faint")}>
              {text.length}/{limit}
            </span>
          )}
        </div>
        <Button type="submit" variant="primary" disabled={!canAdd}>
          {t("Add")}
        </Button>
      </form>
      {tooLong && <p className="mb-2 text-[12.5px] text-bad">{t("An entry can be at most {n} characters.", { n: limit })}</p>}
      {view && <Usage used={view.used} limit={view.limit} saving={saving} />}

      {failure && <Notice>{memoryError(lang, failure.e, limit, failure.loading)}</Notice>}
      {!view && !failure && (
        <p className="appear-late flex items-center gap-2 py-6 text-[13px] text-muted">
          <Spinner />
          {t("Loading…")}
        </p>
      )}

      {view && (
        <>
          {view.pending.length > 0 && (
            <Section title={t("To confirm")} hint={t("Arc proposed these from your chats. They are used only once you confirm them.")}>
              <List label={t("To confirm")}>
                {view.pending.map((e) => (
                  <li key={e.id} className="flex items-start gap-3 bg-accent-soft/40 px-4 py-3">
                    <EntryText entry={e} origin={entryOrigin(lang, e)} />
                    <div className="flex shrink-0 gap-1.5">
                      <Button variant="primary" disabled={saving} onClick={() => void change(() => host.confirm(e.id))}>
                        <Check size={14} />
                        {t("Confirm")}
                      </Button>
                      <Button disabled={saving} onClick={() => setAsking({ kind: "entry", item: e })}>
                        {t("Delete")}
                      </Button>
                    </div>
                  </li>
                ))}
              </List>
            </Section>
          )}

          <Section title={t("In memory")}>
            {view.entries.length === 0 ? (
              <p className="rounded-xl border border-dashed border-line px-4 py-6 text-center text-[13px] text-muted">{t("Arc does not know anything about you yet. Add an entry above or ask for it in a chat.")}</p>
            ) : (
              <List label={t("In memory")}>
                {view.entries.map((e) => (
                  <EntryRow key={e.id} entry={e} limit={limit} saving={saving} onSave={(text) => change(() => host.edit(e.id, text))} onDelete={() => setAsking({ kind: "entry", item: e })} />
                ))}
              </List>
            )}
          </Section>

          {(learned || skills) && (
            <Section title={t("What I learned")} hint={t("Notes from your corrections and confirmed deliveries. Similar jobs read at most three of them.")}>
              {skills && <Skills host={host} known={skills} strategies={strategies} setStrategies={setStrategies} onChange={setSkills} onFailure={(e) => setFailure({ e })} />}
              {!learned ? null : learned.length === 0 ? (
                skills?.skills.length || strategies.length ? null :
                <p className="rounded-xl border border-dashed border-line px-4 py-6 text-center text-[13px] text-muted">{t("Nothing yet. When you say in a chat that a delivery works, or what is wrong with it, Arc keeps a note for similar jobs.")}</p>
              ) : (
                <List label={t("What I learned")}>
                  {learned.map((l) => (
                    <li key={l.id} className="group flex items-start gap-3 px-4 py-3">
                      <EntryText entry={l} origin={learnedOrigin(lang, l)} />
                      <IconButton label={t("Delete: {text}", { text: excerpt(l.text) })} disabled={saving} onClick={() => setAsking({ kind: "learned", item: l })} className="shrink-0 hover:text-bad">
                        <Trash2 size={15} />
                      </IconButton>
                    </li>
                  ))}
                </List>
              )}
            </Section>
          )}

          <Instructions />

          <Section title={t("Models outside this Mac")}>
            <div className="flex items-center gap-4 rounded-xl border border-line bg-raised px-4 py-3">
              <div className="min-w-0 flex-1">
                <p className="text-[13.5px]">{t("Use the memory with models outside this Mac too")}</p>
                <p className="mt-0.5 text-[12.5px] text-muted">{t("When off, a cloud model answers without what Arc knows about you. Local models always use it.")}</p>
              </div>
              <Switch checked={view.cloud} disabled={saving} label={t("Use the memory with models outside this Mac too")} onChange={(on) => void change(() => host.cloud(on))} />
            </div>
          </Section>
        </>
      )}

      {asking?.kind === "entry" && (
        <ConfirmDialog
          title={t("Delete this memory?")}
          text={t("“{text}” no longer stays in Arc’s memory. This cannot be undone.", { text: excerpt(asking.item.text) })}
          action={t("Delete")}
          danger
          onConfirm={() => change(() => host.remove(asking.item.id)).then(() => undefined)}
          onClose={() => setAsking(null)}
        />
      )}
      {asking?.kind === "learned" && (
        <ConfirmDialog
          title={t("Delete this note?")}
          text={t("“{text}” will no longer be given to similar jobs. This cannot be undone.", { text: excerpt(asking.item.text) })}
          action={t("Delete")}
          danger
          onConfirm={() => forget(asking.item)}
          onClose={() => setAsking(null)}
        />
      )}
    </>
  );
}

/**
 * The guides Arc wrote from jobs the person let stand (learned_skills.rs). Archive takes one out of what
 * Arc reads. The host keeps user-archived guides available for Undo across visits.
 */
function Skills({ host, known, strategies, setStrategies, onChange, onFailure }: {
  host: MemoryApi; known: LearnedSkills; strategies: StrategyDraft[]; setStrategies: (drafts: StrategyDraft[]) => void; onChange: (s: LearnedSkills) => void; onFailure: (e: unknown) => void }) {
  const t = useT();
  const lang = useLang();
  const [legacyArchive, setLegacyArchive] = useState<LearnedSkill[]>([]);
  const archived = known.archived ?? legacyArchive;
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<(GuideVersions & { name: string }) | null>(null);
  const [changed, setChanged] = useState(false);
  const [strategy, setStrategy] = useState<StrategyDraft | null>(null);
  const [stale, setStale] = useState(false);
  const decide = async (action: "approve" | "dismiss") => {
    if (!strategy || busy) return;
    setBusy(true);
    try {
      const page = await host.decideStrategy(strategy.token, action);
      onChange(page);
      setStrategies(page.drafts);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        setStale(true);
        setStrategies([]);
        try {
          setStrategies((await host.strategyDrafts()).drafts);
        } catch (error) { onFailure(error); }
      } else onFailure(e);
    } finally {
      setStrategy(null);
      setBusy(false);
    }
  };
  const compare = async (name: string) => {
    setBusy(true);
    setChanged(false);
    try {
      setReview({ ...await host.guideVersions(name), name });
    } catch (e) {
      onFailure(e);
    } finally { setBusy(false); }
  };
  const rollback = async () => {
    if (!review || busy || changed) return;
    setBusy(true);
    try {
      onChange(await host.rollbackGuide(review.name, review.token));
      setReview(null);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setChanged(true);
      else {
        setReview(null);
        onFailure(e);
      }
    } finally { setBusy(false); }
  };
  const move = async (skill: LearnedSkill, archive: boolean) => {
    setBusy(true);
    try {
      const page = await (archive ? host.archiveSkill(skill.name) : host.restoreSkill(skill.name));
      onChange(page);
      // Older hosts omit the archive even after archiving. Keep immediate Undo for them.
      if (!page.archived) {
        setLegacyArchive((a) => (archive ? [...a, skill] : a.filter((s) => s.name !== skill.name)));
      }
    } catch (e) {
      onFailure(e);
    } finally {
      setBusy(false);
    }
  };
  const rows = [...known.skills.map((s) => ({ s, gone: false })), ...archived.filter((a) => !known.skills.some((s) => s.name === a.name)).map((s) => ({ s, gone: true }))];
  return (
    <div className="mb-4">
      {stale && <p role="alert" className="text-[13px] text-bad">{t("The evidence changed. Review the available strategies again.")}</p>}
      {known.on && strategies.length > 0 && (
        <div className="mb-4">
          <h3 className="mb-1.5 text-[13px] font-semibold">{t("Strategies to review")}</h3>
          <List label={t("Strategies to review")}>
            {strategies.map((draft) => (
              <li key={draft.token} className="flex items-center gap-3 px-4 py-3">
                <p className="min-w-0 flex-1 text-[13px] break-words">{draft.description}</p>
                <Button size="sm" disabled={busy} onClick={() => { setStale(false); setStrategy(draft); }}>{t("Review strategy")}</Button>
              </li>
            ))}
          </List>
        </div>
      )}
      {strategy && <Dialog title={t("Review strategy")} description={strategy.name} onClose={() => { if (!busy) setStrategy(null); }} width={640} tall
        footer={<>
          <Button variant="quiet" disabled={busy} onClick={() => setStrategy(null)}>{t("Cancel")}</Button>
          <Button disabled={busy} onClick={() => void decide("dismiss")}>{t("Dismiss strategy")}</Button>
          <Button variant="primary" disabled={busy} onClick={() => void decide("approve")}>{t("Enable guide")}</Button>
        </>}>
        <div className="space-y-3 text-[13px]">
          <p>{t("The same check passed after edits in {n} projects.", { n: strategy.projects })}</p>
          {strategy.setbacks > 0 && <p>{t("Earlier results include {n} incomplete or failed attempts.", { n: strategy.setbacks })}</p>}
          <p className="text-muted">{t("The guide combines repeated steps with general advice. Passing a check does not prove which edit helped or confirm delivery quality. Arc can read this guide only after you enable it.")}</p>
          <h3 className="font-semibold">{strategy.description}</h3>
          <pre className="whitespace-pre-wrap break-words rounded-lg border border-line p-3 text-[12px]">{strategy.body}</pre>
          <p className="text-muted">{t("Dismissing this strategy stops future suggestions for this pattern.")}</p>
        </div>
      </Dialog>}
      {review && <Dialog title={t("Compare versions")} description={review.name} onClose={() => { if (!busy) setReview(null); }} width={720} tall
        footer={<>
          <Button variant="quiet" disabled={busy} onClick={() => setReview(null)}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={busy || changed} onClick={() => void rollback()}>{t("Restore previous version")}</Button>
        </>}>
        <div className="space-y-4 text-[13px]">
          {([[t("Current version"), review.current], [t("Previous version"), review.previous]] as const).map(([label, text]) =>
            <div key={label}>
              <h3 className="mb-1 font-semibold">{label}</h3>
              <pre className="whitespace-pre-wrap break-words rounded-lg border border-line p-3 text-[12px]">{text}</pre>
            </div>)}
          {changed && <p role="alert" className="text-bad">{t("This guide changed. Compare the versions again.")}</p>}
        </div>
      </Dialog>}
      {!known.on && <p className="mb-2 text-[12.5px] text-muted">{t("«Learn from my use» is off: Arc writes no new guides and uses none it learned. Turn it on in Capabilities.")}</p>}
      {rows.length > 0 && (
        <>
          {known.on && known.skills.length > 0 && <p className="mb-1.5 text-[12.5px] text-muted">{t("Arc can read these guides in similar jobs.")}</p>}
          <List label={t("Guides learned")}>
            {rows.map(({ s, gone }) => (
              <li key={s.name} className={cx("flex items-start gap-3 px-4 py-3", gone && "opacity-70")}>
                <div className="min-w-0 flex-1">
                  <p className="font-mono text-[13px] break-words">{s.name}</p>
                  <p className="text-[13px] break-words text-muted">{s.description}</p>
                  <p className="mt-0.5 text-[11.5px] text-faint">{gone ? t("Archived: Arc no longer uses it.") : skillOrigin(lang, s)}</p>
                  {!gone && known.on && s.revisable && <Button size="sm" variant="quiet" disabled={busy} onClick={() => void compare(s.name)}>{t("Compare versions")}</Button>}
                </div>
                {gone ? (
                  <Button size="sm" disabled={busy} onClick={() => void move(s, false)}>
                    {t("Undo")}
                  </Button>
                ) : (
                  <IconButton label={t("Archive: {name}", { name: s.name })} disabled={busy} onClick={() => void move(s, true)} className="shrink-0">
                    <Archive size={15} />
                  </IconButton>
                )}
              </li>
            ))}
          </List>
        </>
      )}
    </div>
  );
}

function Usage({ used, limit, saving }: { used: number; limit: number; saving: boolean }) {
  const t = useT();
  const share = limit > 0 ? Math.min(1, used / limit) : 0;
  return (
    <div className="mb-6 flex items-center gap-3">
      <div className="h-1 w-32 overflow-hidden rounded-full bg-line" aria-hidden>
        <div className={cx("h-full rounded-full", share > 0.9 ? "bg-warn" : "bg-accent")} style={{ width: `${share * 100}%` }} />
      </div>
      <span className="text-[12px] text-muted tabular-nums">{t("{used} of {limit} characters used", { used, limit })}</span>
      {saving && (
        <span className="appear-late ml-auto flex items-center gap-1.5 text-[12px] text-muted">
          <Spinner />
          {t("Saving…")}
        </span>
      )}
    </div>
  );
}

function EntryText({ entry, origin }: { entry: { text: string }; origin: string }) {
  return (
    <div className="min-w-0 flex-1">
      <p className="text-[13.5px] break-words whitespace-pre-wrap">{entry.text}</p>
      {origin && <p className="mt-0.5 text-[11.5px] text-faint">{origin}</p>}
    </div>
  );
}

/** A confirmed entry: Edit opens it in place (Enter saves, Esc cancels); unchanged text closes without a request. */
function EntryRow({ entry, limit, saving, onSave, onDelete }: { entry: MemoryEntry; limit: number; saving: boolean; onSave: (text: string) => Promise<boolean>; onDelete: () => void }) {
  const t = useT();
  const lang = useLang();
  const [editing, setEditing] = useState<string | null>(null);
  const save = async () => {
    const text = editing?.trim() ?? "";
    if (text === entry.text.trim()) return setEditing(null);
    if (text && text.length <= limit && (await onSave(text))) setEditing(null);
  };
  if (editing !== null) {
    return (
      <li className="px-4 py-3">
        <textarea
          autoFocus
          onFocus={(e) => e.currentTarget.select()}
          value={editing}
          rows={2}
          aria-label={t("Memory entry")}
          onChange={(e) => setEditing(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void save();
            } else if (e.key === "Escape") setEditing(null);
          }}
          className={cx(inputClass, "resize-none")}
        />
        <div className="mt-2 flex justify-end gap-2">
          <Button variant="quiet" onClick={() => setEditing(null)}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={saving || !editing.trim() || editing.trim().length > limit} onClick={() => void save()}>
            {t("Save")}
          </Button>
        </div>
      </li>
    );
  }
  return (
    <li className="group flex items-start gap-3 px-4 py-3">
      <EntryText entry={entry} origin={entryOrigin(lang, entry)} />
      <div className="flex shrink-0 gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
        <IconButton label={t("Edit: {text}", { text: excerpt(entry.text) })} disabled={saving} onClick={() => setEditing(entry.text)}>
          <Pencil size={15} />
        </IconButton>
        <IconButton label={t("Delete: {text}", { text: excerpt(entry.text) })} disabled={saving} onClick={onDelete} className="hover:text-bad">
          <Trash2 size={15} />
        </IconButton>
      </div>
    </li>
  );
}

/** Earendel's ARC.md (`<support>/ARC.md`): the person's instructions for every project, read by every
 *  job like a global CLAUDE.md. A project's own AGENTS.md or CLAUDE.md is read too, after it. */
function Instructions() {
  const t = useT();
  const host = memoryApi(api());
  const [text, setText] = useState<string | null>(null);
  const [saved, setSaved] = useState("");
  const [state, setState] = useState<"idle" | "saving" | "saved" | "failed">("idle");
  useEffect(() => {
    host.instructions().then((r) => { setText(r.text); setSaved(r.text); }).catch(() => setText(null));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (text === null) return null;
  const save = () => {
    setState("saving");
    host.saveInstructions(text).then((r) => { setSaved(r.text); setState("saved"); }).catch(() => setState("failed"));
  };
  return (
    <Section title={t("Instructions for every project (ARC.md)")} hint={t("Arc reads them at the start of every job, on every project. A project's own AGENTS.md or CLAUDE.md is read too.")}>
      <textarea
        aria-label={t("Instructions for every project (ARC.md)")}
        className={cx(inputClass, "min-h-28 w-full resize-y font-mono text-[12.5px]")}
        value={text}
        placeholder={t("For example: write the code comments in English; use tabs; always add a README.")}
        onChange={(e) => { setText(e.target.value); setState("idle"); }}
      />
      <div className="mt-2 flex items-center gap-3">
        <Button size="sm" disabled={text === saved || state === "saving"} onClick={save}>{t("Save")}</Button>
        {state === "saved" && <span className="text-[12.5px] text-muted">{t("Saved.")}</span>}
        {state === "failed" && <span className="text-[12.5px] text-bad">{t("Not saved. Try again.")}</span>}
      </div>
    </Section>
  );
}

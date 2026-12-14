import { useEffect, useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Field, Notice, Select } from "@/kit";
import { Group, HostChoices, NeedsApp, Page, Row } from "../controls";
import { PREFS, setPref, usePref, writeHostPrefs } from "../prefs";
import { shellCall } from "../shell";
import { parseEnv } from "../workspace";
import { FolderChoice } from "./FolderChoice";
import { FoundRepositories } from "./FoundRepositories";
import type { PageProps } from "./types";

export function Workspace({ sub, title, summary }: PageProps) {
  const t = useT();
  const folder = usePref("EarendelWorkFolder");
  return (
    <Page title={title} summary={summary}>
      {sub === 0 && (
        <Group>
          <HostChoices place="row" what={t("Workspace")}>
            <FolderChoice item="workFolder" path={folder} onChange={(p) => setPref("EarendelWorkFolder", p)} />
          </HostChoices>
        </Group>
      )}
      {sub === 1 && <Repositories />}
      {sub === 2 && <Terminal />}
    </Page>
  );
}

function Repositories() {
  const t = useT();
  const roots = usePref("EarendelRepoRoots");
  const excludes = usePref("EarendelRepoExcludes");
  const pick = shellCall("pickFiles");
  return (
    <Group>
      <HostChoices place="row" what={t("Workspace")}>
      <Row
        item="repoRoots"
        below={
          roots.length > 0 && (
            <ul className="space-y-1">
              {roots.map((r) => (
                <li key={r} className="flex items-center gap-2">
                  <code className="min-w-0 flex-1 truncate rounded bg-panel px-2 py-1 text-[12px] text-muted">{r}</code>
                  <Button variant="quiet" onClick={() => setPref("EarendelRepoRoots", roots.filter((x) => x !== r))}>
                    {t("Remove")}
                  </Button>
                </li>
              ))}
            </ul>
          )
        }
      >
        {pick ? (
          <Button
            onClick={async () => {
              const picked = await pick({ directory: true, multiple: true, title: t("Look for repositories in") });
              setPref("EarendelRepoRoots", [...new Set([...roots, ...picked])]);
            }}
          >
            {t("Add…")}
          </Button>
        ) : (
          <NeedsApp />
        )}
        {roots.length > 0 && (
          <Button variant="quiet" onClick={() => setPref("EarendelRepoRoots", [])}>
            {t("Clear")}
          </Button>
        )}
      </Row>
      <Row item="repoExcludes">
        <Field
          label={t("Exclude")}
          width="w-72"
          value={excludes.join(", ")}
          onSave={(v) => setPref("EarendelRepoExcludes", v.split(",").map((x) => x.trim()).filter(Boolean))}
        />
      </Row>
      </HostChoices>
      <FoundRepositories />
    </Group>
  );
}

const PROMPT = "~/earendel  main ❯ ";

function Terminal() {
  const t = useT();
  const font = usePref("EarendelTerminalFont");
  const env = usePref("EarendelTerminalEnv");
  const [fonts, setFonts] = useState<string[]>([]);
  // The text being written; null while it is the host's. The host checks it again and says why it refuses.
  const [editing, setEditing] = useState<string | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const draft = editing ?? env;
  const list = shellCall("fonts");
  useEffect(() => {
    void list?.({ monospaced: true }).then(setFonts);
  }, [list]);
  const { problems } = parseEnv(draft);
  const standard = PREFS.EarendelTerminalFont.standard;
  return (
    <Group>
      <Row
        item="terminalFont"
        below={
          <div className="rounded-lg bg-[#111] px-3 py-2 text-[13px] text-[#e6e6e6]" style={{ fontFamily: `"${font}", ui-monospace, monospace` }}>
            {PROMPT}
            <span className="text-[#8cc8e2]">npm test</span>
          </div>
        }
      >
        <Select label={t("Terminal font")} value={font} options={[...new Set([standard, ...fonts, font])].map((f) => ({ id: f, label: f === standard ? t("{font} (bundled)", { font: f }) : f }))} onChange={(v) => setPref("EarendelTerminalFont", v)} />
      </Row>
      <Row
        item="terminalEnv"
        below={
          <div className="space-y-2">
            <HostChoices what={t("Terminal variables")}>
            <textarea
              value={draft}
              onChange={(e) => {
                setEditing(e.target.value);
                setRefused(null);
              }}
              onBlur={async () => {
                if (editing === null || problems.length > 0) return;
                if (editing === env) return setEditing(null);
                const r = await writeHostPrefs({ EarendelTerminalEnv: editing });
                if (r.ok) setEditing(null);
                else setRefused(r.reason);
              }}
              aria-label={t("Terminal variables")}
              rows={5}
              spellCheck={false}
              placeholder="LANG=en_US.UTF-8"
              className="w-full rounded-md border border-edge bg-raised px-2 py-1.5 font-mono text-[12.5px] focus-visible:outline-2 focus-visible:outline-accent"
            />
            </HostChoices>
            {refused && <Notice tone="warn">{t("Not saved: {error}", { error: refused })}</Notice>}
            {problems.map((p) => (
              <Notice key={p.text + JSON.stringify(p.vars)} tone="warn">{t(p.text, p.vars)}</Notice>
            ))}
            {problems.length > 0 && <p className="text-[12px] text-muted">{t("Not saved until every line is accepted.")}</p>}
          </div>
        }
      />
    </Group>
  );
}

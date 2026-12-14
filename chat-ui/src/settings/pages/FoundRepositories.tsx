import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button } from "@/kit";
import { projects } from "@/workspace/projects/api";
import { leftOutText, parseProject, projectRefusal } from "@/workspace/projects/model";
import { refusalOf } from "@/workspace/undo/source";
import { HostMissing, Row, type Say } from "../controls";
import { useHostRead } from "../host";
import { usePref } from "../prefs";
import { parseRepositories, REPOSITORIES_PATH, REPOSITORY_LIMIT, type Repository } from "../repositories";

/** The repositories the host found under the chosen folders, each with Import… (a copy among Arc's projects, the
 *  projects' own route, as today's Importa opened the developer window's import). Read again when the folders or
 *  the exclusions change. */
export function FoundRepositories() {
  const roots = usePref("EarendelRepoRoots");
  const excludes = usePref("EarendelRepoExcludes");
  return <Found key={JSON.stringify([roots, excludes])} />;
}

function Found() {
  const t = useT();
  const read = useHostRead(REPOSITORIES_PATH, parseRepositories);
  const [importing, setImporting] = useState<string | null>(null);
  const [said, setSaid] = useState<{ path: string; say: Say } | null>(null);
  if (read.missing) return <Row item="repoList" below={<HostMissing what={t("The list of repositories")} />} />;
  const data = read.data;
  const n = data?.repositories.length ?? 0;
  const summary: Say = read.error
    ? { text: read.error, problem: true }
    : {
        text: !data
          ? t("Looking for repositories…")
          : data.roots.length === 0
            ? t("Add a folder to look for them.")
            : n === 0
              ? t("No git repositories in these folders.")
              : data.truncated
                ? t("{n} found. The search stops at {limit}: choose a narrower folder to see the others.", { n, limit: REPOSITORY_LIMIT })
                : n === 1
                  ? t("1 found.")
                  : t("{n} found.", { n }),
      };

  const importRepository = async (r: Repository) => {
    setImporting(r.path);
    setSaid({ path: r.path, say: { text: t("Creating the working copy…") } });
    try {
      const project = parseProject(await projects.importFolder(r.path));
      if (!project) return setSaid({ path: r.path, say: { text: projectRefusal(t, 200), problem: true } });
      const copy = t("Copy ready. Files copied: {files}. Files excluded: {excluded}. Original preserved.", { files: project.files, excluded: project.excluded });
      const { short } = leftOutText(t, project.leftOut);
      setSaid({ path: r.path, say: { text: short ? `${copy} ${t("Left out: {list}.", { list: short })}` : copy } });
    } catch (e) {
      const refusal = refusalOf(e);
      setSaid({ path: r.path, say: { text: projectRefusal(t, refusal.status, refusal.reason), problem: true } });
    } finally {
      setImporting(null);
    }
  };

  return (
    <>
      <Row item="repoList" say={summary} />
      {data?.repositories.map((r) => (
        <Row key={r.path} title={r.name} detail={<code className="text-[12px]">{r.path}</code>} say={said?.path === r.path ? said.say : null}>
          <Button disabled={importing !== null} onClick={() => void importRepository(r)}>
            {t("Import…")}
          </Button>
        </Row>
      ))}
    </>
  );
}

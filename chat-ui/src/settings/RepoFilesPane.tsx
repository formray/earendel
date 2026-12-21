import { useEffect, useState } from "react";
import { ArrowDownToLine, ArrowUpRight } from "lucide-react";
import { useLang, useT } from "@/i18n/i18n";
import { Button, Select } from "@/kit";
import { hostSend } from "./host";
import { downloadTitle, filesPath, parseFiles, type RepoFiles } from "./modelSearch";
import type { PopularRepo } from "./popularity";
import { openLink } from "./shell";
import { size } from "./units";

export type FileActions = {
  onDownload: (files: RepoFiles, file: string) => void;
  started: Record<string, boolean>;
  onCheck: () => void;
};

// Mount only on disclosure. A slow reply cannot select a file in a different repository.
export function RepoFilesPane({ repo, actions, model }: { repo: string; actions: FileActions; model?: PopularRepo }) {
  const t = useT();
  const lang = useLang();
  const [files, setFiles] = useState<RepoFiles | null>();
  const [projector, setProjector] = useState("");
  const [variant, setVariant] = useState("");
  useEffect(() => {
    let current = true;
    void hostSend("GET", filesPath(repo)).then((r) => {
      if (current) setFiles(r.ok ? parseFiles(repo, r.value) : null);
    });
    return () => { current = false; };
  }, [repo]);
  const extra = files?.projectors.find((p) => p.file === projector);
  const selected = files?.files.length === 1 ? files.files[0] : files?.files.find((f) => f.file === variant);
  const names = files?.files.map(({ file }) => file) ?? [];
  // Hide only the identical prefix. The exact filename remains in the details.
  const prefix = names[0]?.split("-").slice(0, -1) ?? [];
  while (prefix.length && !names.every((n) => n.startsWith(prefix.join("-") + "-"))) prefix.pop();
  const cut = prefix.length ? prefix.join("-").length + 1 : 0;
  const pending = !!selected && actions.started[`${repo}/${selected.file}`];
  return (
    <div className="@container space-y-3 rounded-lg bg-panel/70 p-3.5 text-[12.5px]">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button type="button" className="focus-ring inline-flex items-center gap-1 rounded text-accent hover:underline" onClick={() => openLink(`https://huggingface.co/${repo}`)}>
          {t("View repository")} <ArrowUpRight size={13} aria-hidden />
        </button>
        {files && <span className="text-muted">{files.license && files.license !== "other" ? t("License {name}", { name: files.license }) : t("Check the license on Hugging Face")}</span>}
      </div>
      {files === undefined ? <p role="status">{t("Loading files…")}</p> : !files ? (
        <p role="alert" className="text-warn">{t("Could not load files. Check your connection and try again.")}</p>
      ) : !files.files.length ? (
        <p>{t("No complete GGUF with a verified file reference. Split files and separate draft models are excluded.")}</p>
      ) : (
        <>
          <div className="grid gap-3 @min-[460px]:grid-cols-2">
            <div className="min-w-0 space-y-1">
              <p className="font-medium">{t("Model variant")}</p>
              {files.files.length === 1 ?
                <p className="break-all">{files.files[0]!.file}</p> :
                <Select wide value={variant} label={t("Model variant")} onChange={setVariant} options={[
                  { id: "", label: t("Choose a variant") },
                  ...files.files.map((f) => ({ id: f.file, label: `${f.file.slice(cut, -5)} · ${size(f.size, lang)}` })),
                ]} />}
            </div>
            {files.projectors.length > 0 && (
              <div className="min-w-0 space-y-1">
                <p className="font-medium">{t("Image projector")}</p>
                <Select wide value={projector} disabled={pending} label={t("Image projector")} onChange={setProjector} options={[
                  { id: "", label: t("Model only") },
                  ...files.projectors.map((p) => ({ id: p.file, label: `${p.file} · +${size(p.size_bytes!, lang)}` })),
                ]} />
              </div>
            )}
          </div>
          <p className="text-muted">{t("Smaller files save space. Higher compression can reduce accuracy.")}</p>
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3">
            <p className="min-w-0 flex-[1_1_185px] text-muted">{t("Earendel checks the file and measures memory before you choose a level.")}</p>
            {pending && <Button size="sm" onClick={actions.onCheck}>{t("Check downloads")}</Button>}
            <Button variant="primary" disabled={!selected || pending} onClick={() => selected && actions.onDownload({ ...files, projectors: extra ? [extra] : [] }, selected.file)}>
              <ArrowDownToLine size={14} aria-hidden />
              {pending ? t("Downloading…") : selected ? downloadTitle(selected.size + (extra?.size_bytes ?? 0), lang) : t("Download")}
            </Button>
          </div>
          <details className="space-y-1 text-[12px] text-muted [overflow-wrap:anywhere]">
            <summary className="focus-ring cursor-pointer font-medium">{t("Technical details")}</summary>
            <p>{repo} · {files.revision.slice(0, 8)}</p>
            {files.base && <p>{t("Base model reported by the publisher")} · {files.base}</p>}
            {model && <p>{t("Total parameters reported by Hugging Face")} · {model.parameters.toLocaleString(lang)} {model.architecture}</p>}
            {selected && <p>{selected.file} · SHA-256 {selected.sha256}</p>}
          </details>
        </>
      )}
    </div>
  );
}

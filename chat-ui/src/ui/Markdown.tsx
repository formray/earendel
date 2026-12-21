import { memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeKatex from "rehype-katex";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import { dollarMath } from "@/state/math";
import { splitStreaming } from "@/state/stream";
import { Check, Copy } from "lucide-react";
import { useT } from "@/i18n/i18n";
import { answerLink, followAnswerLink, loopbackPath, openDeliveredPage } from "@/state/answerLinks";
import { remarkSources, sourceIds, type AnswerSource } from "@/state/sources";
import { SourceChip } from "./Sources";
import { copyText } from "./common";

type Highlighter = Awaited<ReturnType<typeof import("shiki")["createHighlighter"]>>;
let highlighter: Promise<Highlighter> | null = null;
const loaded = new Set<string>();

async function highlight(code: string, lang: string): Promise<string | null> {
  const shiki = await import("shiki");
  highlighter ??= shiki.createHighlighter({ themes: ["github-light", "github-dark"], langs: [] });
  const h = await highlighter;
  const known = (shiki.bundledLanguages as Record<string, unknown>)[lang] ? lang : null;
  if (!known) return null;
  if (!loaded.has(known)) {
    await h.loadLanguage(known as Parameters<Highlighter["loadLanguage"]>[0]);
    loaded.add(known);
  }
  return h.codeToHtml(code, { lang: known, themes: { light: "github-light", dark: "github-dark" }, defaultColor: "light" });
}

/** A fenced code block: plain text at once, highlighted when Shiki is ready (never blocks streaming). */
export function CodeBlock({ code, lang, streaming }: { code: string; lang: string; streaming?: boolean }) {
  const t = useT();
  const [html, setHtml] = useState<{ code: string; html: string } | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (streaming) return;
    let alive = true;
    highlight(code, lang.toLowerCase())
      .then((h) => alive && h && setHtml({ code, html: h }))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [code, lang, streaming]);
  return (
    <div className="code-block group/code relative my-2 overflow-hidden rounded-lg border border-line bg-raised">
      <div className="flex items-center justify-between border-b border-line px-3 py-1 text-[11.5px] text-faint">
        <span>{lang || "text"}</span>
        <button
          type="button"
          className="inline-flex items-center gap-1 rounded px-1 py-0.5 hover:text-ink"
          onClick={async () => {
            if (await copyText(code)) {
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            }
          }}
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
          {copied ? t("Copied") : t("Copy")}
        </button>
      </div>
      {html && html.code === code ? (
        <div dangerouslySetInnerHTML={{ __html: html.html }} />
      ) : (
        <pre className="shiki m-0 overflow-x-auto px-4 py-3 font-mono text-[12.5px] leading-[1.55]">
          <code>{code}</code>
        </pre>
      )}
    </div>
  );
}

function components(streaming: boolean, sources: AnswerSource[], page?: string): Components {
  return {
    code({ className, children }) {
      const text = String(children ?? "");
      const lang = /language-([\w+#.-]+)/.exec(className ?? "")?.[1];
      if (!lang && !text.includes("\n")) return <code>{children}</code>;
      return <CodeBlock code={text.replace(/\n$/, "")} lang={lang ?? ""} streaming={streaming} />;
    },
    pre({ children }) {
      return <>{children as ReactNode}</>;
    },
    a({ href, children }) {
      const ids = sourceIds(href);
      if (ids) return <SourceChip ids={ids} sources={sources} />;
      const link = answerLink(href);
      // In a delivered page's card, the project's own server on this Mac is the live preview of that page.
      const local = page ? loopbackPath(href) : null;
      if (page && local != null)
        return (
          <a
            href={href}
            onClick={(e) => {
              e.preventDefault();
              void openDeliveredPage(page, local);
            }}
          >
            {children}
          </a>
        );
      return (
        <a
          href={href}
          target="_blank"
          rel="noreferrer noopener"
          onClick={
            link
              ? (e) => {
                  e.preventDefault();
                  followAnswerLink(link);
                }
              : undefined
          }
        >
          {children}
        </a>
      );
    },
  };
}

// A single newline is a line break, as in 0.5's chat (marked with `breaks: true`); code and tables keep theirs.
const remark = [remarkGfm, [remarkMath, { singleDollarTextMath: false }], remarkBreaks] as never;
const rehype = [[rehypeKatex, { throwOnError: false, strict: "ignore" }]] as never;

const NO_SOURCES: AnswerSource[] = [];

/** Arc's Markdown as written: the host never escapes for a renderer (inventory 3.14). An answer's `[n]` that names
 *  one of its `sources` (1.38.0, files 1.42.0) is drawn as today's citation chip. `page`: the delivered page's
 *  artifact, whose project's links to this Mac open its live preview. */
export const Markdown = memo(function Markdown({ text, streaming = false, sources = NO_SOURCES, page }: { text: string; streaming?: boolean; sources?: AnswerSource[]; page?: string }) {
  if (!streaming)
    return (
      <div className="prose-arc">
        <Block text={text} streaming={false} sources={sources} page={page} />
      </div>
    );
  // While text arrives, finished blocks stay as they are and only the last one is parsed again;
  // when the turn ends the whole answer is drawn once, as above.
  const { stable, tail } = splitStreaming(text);
  return (
    <div className="prose-arc">
      {stable.map((piece, i) => (
        <Block key={i} text={piece} streaming sources={sources} />
      ))}
      {/* Give each new tail its own first draw. Reusing the previous one briefly repeats the finished block. */}
      {tail.trim() && <CalmBlock key={stable.length} text={tail} sources={sources} />}
    </div>
  );
});

const Block = memo(function Block({ text, streaming, sources, page }: { text: string; streaming: boolean; sources: AnswerSource[]; page?: string }) {
  const plugins = sources.length ? ([...remark, remarkSources(new Set(sources.map((s) => s.index)))] as never) : remark;
  return (
    <ReactMarkdown remarkPlugins={plugins} rehypePlugins={rehype} components={components(streaming, sources, page)}>
      {dollarMath(text)}
    </ReactMarkdown>
  );
});

/**
 * The block still being written. Leave twice the last drawing cost (16-250 ms) between
 * draws, counting time already spent waiting for text. A burst shares one pending draw.
 */
function CalmBlock({ text, sources }: { text: string; sources: AnswerSource[] }) {
  const [shown, setShown] = useState(text);
  const latest = useRef(text);
  const timer = useRef<number | null>(null);
  const started = useRef<number | null>(null);
  const nextDraw = useRef(0);
  useEffect(() => {
    latest.current = text;
    if (timer.current != null || shown === text) return;
    timer.current = window.setTimeout(() => {
      timer.current = null;
      started.current = performance.now();
      setShown(latest.current);
    }, Math.max(0, nextDraw.current - performance.now()));
  }, [text, shown]);
  useLayoutEffect(() => {
    const now = performance.now();
    const cost = started.current == null ? 0 : now - started.current;
    nextDraw.current = now + Math.min(250, Math.max(16, cost * 2));
  }, [shown]);
  useEffect(
    () => () => {
      if (timer.current != null) window.clearTimeout(timer.current);
    },
    [],
  );
  return <Block text={shown} streaming sources={sources} />;
}

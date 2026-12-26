import { memo } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkBreaks from "remark-breaks";

// An external reply is untrusted. Keep the structure of reviews and tables while
// stripping active content and leaving the exact original for "Add to draft".
export const AgentReply = memo(function AgentReply({ text }: { text: string }) {
  return <div className="prose-arc max-h-60 overflow-auto rounded-control bg-panel p-2 leading-relaxed select-text [&_pre]:overflow-auto [&_table]:text-[12px]">
    <ReactMarkdown skipHtml remarkPlugins={[remarkGfm, remarkBreaks]} components={{
      a: ({ children, href }) => href?.startsWith("mailto:") ? <>{children}</> : <span>{children}</span>,
      img: () => null, input: () => null,
    }}>{text}</ReactMarkdown>
  </div>;
});

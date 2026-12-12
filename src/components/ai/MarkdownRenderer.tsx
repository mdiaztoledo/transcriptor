import { Children, cloneElement, isValidElement } from "react";
import type { ReactNode } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";

// Matches both `[Session Title | HH:MM:SS]` and `[HH:MM:SS]` / `[MM:SS]`.
const CITATION_REGEX =
  /\[(?:([^\]|\n]+?)\s*\|\s*)?(\d{1,2}):(\d{2})(?::(\d{2}))?\]/g;

function parseTimestampToMs(
  first: string,
  second: string,
  third?: string
): number {
  if (third !== undefined) {
    const h = Number(first);
    const m = Number(second);
    const s = Number(third);
    return (h * 3600 + m * 60 + s) * 1000;
  }
  const m = Number(first);
  const s = Number(second);
  return (m * 60 + s) * 1000;
}

function injectTimestampButtons(
  node: ReactNode,
  onSeekTimestampMs?: (ms: number) => void,
  onNavigateCitation?: (sessionTitle: string, ms: number) => void
): ReactNode {
  if (!onSeekTimestampMs && !onNavigateCitation) {
    return node;
  }

  return Children.map(node, (child, idx) => {
    if (typeof child === "string") {
      const parts: ReactNode[] = [];
      let lastIndex = 0;
      CITATION_REGEX.lastIndex = 0;
      let match: RegExpExecArray | null = CITATION_REGEX.exec(child);

      if (!match) {
        return child;
      }

      while (match) {
        if (match.index > lastIndex) {
          parts.push(child.slice(lastIndex, match.index));
        }
        const label = match[0];
        const sessionTitle = match[1]?.trim();
        const ms = parseTimestampToMs(match[2], match[3], match[4]);

        parts.push(
          <button
            key={`ts-${idx}-${match.index}`}
            type="button"
            onClick={() => {
              if (sessionTitle && onNavigateCitation) {
                onNavigateCitation(sessionTitle, ms);
              } else if (onSeekTimestampMs) {
                onSeekTimestampMs(ms);
              } else if (sessionTitle && !onNavigateCitation) {
                // No global navigator bound.
              }
            }}
            title={
              sessionTitle
                ? `Abrir «${sessionTitle}» en este instante`
                : "Saltar a este instante en la sesión"
            }
            className="mx-0.5 inline-flex items-center rounded bg-accent-100 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-accent-700 transition hover:bg-accent-200 dark:bg-accent-950 dark:text-accent-300 dark:hover:bg-accent-900"
          >
            {label}
          </button>
        );
        lastIndex = match.index + label.length;
        match = CITATION_REGEX.exec(child);
      }

      if (lastIndex < child.length) {
        parts.push(child.slice(lastIndex));
      }
      return parts;
    }

    if (isValidElement<{ children?: ReactNode }>(child) && child.props.children) {
      return cloneElement(child, {
        ...child.props,
        children: injectTimestampButtons(
          child.props.children,
          onSeekTimestampMs,
          onNavigateCitation
        ),
      });
    }

    return child;
  });
}

/**
 * Removes `[HH:MM:SS]`, `[MM:SS]` and `[Título | HH:MM:SS]` references from text
 * for display. Mirrors the Rust `strip_timestamps` used on export.
 */
export function stripTimestamps(text: string): string {
  return text
    .replace(/[ \t]?\((?:[ \t]*\[(?:[^\]|\n]+?[ \t]*\|[ \t]*)?\d{1,2}:\d{2}(?::\d{2})?\][ \t]*[,;]?)+\)/g, "")
    .replace(/[ \t]?\[(?:[^\]|\n]+?[ \t]*\|[ \t]*)?\d{1,2}:\d{2}(?::\d{2})?(?:[ \t]*[-–→][ \t]*\d{1,2}:\d{2}(?::\d{2})?)?\][ \t]?/g, " ")
    // A time reference at the start of a line leaves one stray space behind.
    .replace(/^ (?=\S)/gm, "")
    .replace(/^\s*[-*]\s*$/gm, "")
    .replace(/ +([.,;:)])/g, "$1")
    .replace(/(\S) {2,}/g, "$1 ");
}

interface MarkdownRendererProps {
  content: string;
  onSeekTimestampMs?: (ms: number) => void;
  onNavigateCitation?: (sessionTitle: string, ms: number) => void;
  /** Hide time references on screen (the stored document keeps them). */
  hideTimestamps?: boolean;
}

export function MarkdownRenderer({
  content,
  onSeekTimestampMs,
  onNavigateCitation,
  hideTimestamps = false,
}: MarkdownRendererProps) {
  const shown = hideTimestamps ? stripTimestamps(content) : content;
  return (
    <div className="space-y-2.5 text-sm leading-relaxed text-zinc-800 dark:text-zinc-100 [&_blockquote]:border-l-2 [&_blockquote]:border-accent-400 [&_blockquote]:pl-3 [&_blockquote]:italic [&_code]:rounded [&_code]:bg-zinc-200/70 [&_code]:px-1 [&_code]:py-0.5 [&_code]:font-mono [&_code]:text-xs dark:[&_code]:bg-zinc-800 [&_h1]:text-base [&_h1]:font-bold [&_h2]:mt-3 [&_h2]:text-sm [&_h2]:font-bold [&_h3]:mt-2 [&_h3]:text-xs [&_h3]:font-semibold [&_ol]:list-decimal [&_ol]:space-y-1 [&_ol]:pl-5 [&_pre]:overflow-x-auto [&_pre]:rounded-md [&_pre]:bg-zinc-900 [&_pre]:p-3 [&_pre]:text-xs [&_pre]:text-zinc-100 [&_pre_code]:bg-transparent [&_pre_code]:p-0 [&_table]:w-full [&_table]:border-collapse [&_table]:text-xs [&_td]:border [&_td]:border-zinc-200 [&_td]:px-2.5 [&_td]:py-1.5 dark:[&_td]:border-zinc-700 [&_th]:border [&_th]:border-zinc-200 [&_th]:bg-zinc-100 [&_th]:px-2.5 [&_th]:py-1.5 [&_th]:text-left [&_th]:font-semibold dark:[&_th]:border-zinc-700 dark:[&_th]:bg-zinc-800 [&_ul]:list-disc [&_ul]:space-y-1 [&_ul]:pl-5">
      <Markdown
        remarkPlugins={[remarkGfm]}
        components={{
          p: ({ children }) => (
            <p>
              {injectTimestampButtons(
                children,
                onSeekTimestampMs,
                onNavigateCitation
              )}
            </p>
          ),
          li: ({ children }) => (
            <li>
              {injectTimestampButtons(
                children,
                onSeekTimestampMs,
                onNavigateCitation
              )}
            </li>
          ),
          td: ({ children }) => (
            <td>
              {injectTimestampButtons(
                children,
                onSeekTimestampMs,
                onNavigateCitation
              )}
            </td>
          ),
          th: ({ children }) => (
            <th>
              {injectTimestampButtons(
                children,
                onSeekTimestampMs,
                onNavigateCitation
              )}
            </th>
          ),
          strong: ({ children }) => (
            <strong>
              {injectTimestampButtons(
                children,
                onSeekTimestampMs,
                onNavigateCitation
              )}
            </strong>
          ),
        }}
      >
        {shown}
      </Markdown>
    </div>
  );
}

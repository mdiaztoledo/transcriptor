import { useCallback, useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import { ChevronDown, ChevronUp, Search, X } from "lucide-react";

const MARK_CLASS = "find-hit";
const ACTIVE_CLASS = "find-hit-active";

function normalize(s: string) {
  return s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
}

/** Removes previous highlight marks, restoring the original text nodes. */
function clearMarks(root: HTMLElement) {
  root.querySelectorAll(`mark.${MARK_CLASS}`).forEach((m) => {
    const parent = m.parentNode;
    if (!parent) return;
    parent.replaceChild(document.createTextNode(m.textContent ?? ""), m);
    parent.normalize();
  });
}

/** Wraps every (accent-insensitive) occurrence of `query` in `<mark>`. */
function markAll(root: HTMLElement, query: string): HTMLElement[] {
  const q = normalize(query.trim());
  if (!q) return [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (n) =>
      n.parentElement?.closest("button, input, textarea, mark, [data-find-skip]")
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  const marks: HTMLElement[] = [];
  for (const node of nodes) {
    const text = node.data;
    const norm = normalize(text);
    // NFD removal keeps length for Spanish letters (one base char per code unit after stripping).
    if (norm.length !== text.length) continue;
    let idx = norm.indexOf(q);
    if (idx < 0) continue;
    const frag = document.createDocumentFragment();
    let last = 0;
    while (idx >= 0) {
      if (idx > last) frag.appendChild(document.createTextNode(text.slice(last, idx)));
      const mark = document.createElement("mark");
      mark.className = MARK_CLASS;
      mark.textContent = text.slice(idx, idx + q.length);
      frag.appendChild(mark);
      marks.push(mark);
      last = idx + q.length;
      idx = norm.indexOf(q, last);
    }
    if (last < text.length) frag.appendChild(document.createTextNode(text.slice(last)));
    node.parentNode?.replaceChild(frag, node);
  }
  return marks;
}

/**
 * Small "find in this pane" bar: highlights matches inside `targetRef` and jumps
 * between them. `contentKey` must change whenever the pane content changes.
 */
export function FindInPane({
  targetRef,
  contentKey,
  placeholder = "Buscar en el texto",
  paused = false,
  className = "",
}: {
  targetRef: RefObject<HTMLElement | null>;
  contentKey: unknown;
  placeholder?: string;
  /** While the text is being written (streaming) nothing is highlighted, so the page can grow safely. */
  paused?: boolean;
  className?: string;
}) {
  const [query, setQuery] = useState("");
  const [count, setCount] = useState(0);
  const [current, setCurrent] = useState(0);
  const marks = useRef<HTMLElement[]>([]);

  const focusMatch = useCallback((i: number) => {
    marks.current.forEach((m) => m.classList.remove(ACTIVE_CLASS));
    const m = marks.current[i];
    if (m) {
      m.classList.add(ACTIVE_CLASS);
      m.scrollIntoView({ block: "center", behavior: "smooth" });
    }
  }, []);

  const currentRef = useRef(0);
  currentRef.current = current;

  useEffect(() => {
    const root = targetRef.current;
    if (!root) return;
    let frame = 0;
    let applying = false;
    let observer: MutationObserver | null = null;

    // Marks the matches (again). `keep` keeps the match the user is on after a repaint.
    const apply = (keep: boolean) => {
      applying = true;
      clearMarks(root);
      marks.current = !paused && query.trim().length >= 2 ? markAll(root, query) : [];
      const at = keep ? Math.min(currentRef.current, Math.max(0, marks.current.length - 1)) : 0;
      setCount(marks.current.length);
      setCurrent(at);
      marks.current.forEach((m, i) => m.classList.toggle(ACTIVE_CLASS, i === at));
      if (!keep && marks.current.length) focusMatch(0);
      // Let the mutations caused by our own marks pass before listening again.
      queueMicrotask(() => {
        applying = false;
      });
    };

    // React re-renders may have replaced the nodes: wait a frame for the DOM.
    frame = requestAnimationFrame(() => apply(false));

    // The text can be painted again by someone else (e.g. the chat when it scrolls): the
    // marks would be lost with the old nodes, so they are put back.
    if (!paused && query.trim().length >= 2) {
      observer = new MutationObserver(() => {
        if (applying) return;
        const lost = marks.current.some((m) => !root.contains(m));
        if (!lost) return;
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => apply(true));
      });
      observer.observe(root, { childList: true, subtree: true });
    }
    return () => {
      cancelAnimationFrame(frame);
      observer?.disconnect();
    };
  }, [query, contentKey, targetRef, focusMatch, paused]);

  useEffect(() => {
    const root = targetRef.current;
    return () => {
      if (root) clearMarks(root);
    };
  }, [targetRef]);

  const step = (d: number) => {
    if (!count) return;
    const next = (current + d + count) % count;
    setCurrent(next);
    focusMatch(next);
  };

  return (
    <div className={`flex h-7 items-center gap-1 rounded-md border border-zinc-300 bg-white pr-1 pl-2 dark:border-zinc-700 dark:bg-zinc-950 ${className}`}>
      <Search className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
      <input
        className="h-full w-full min-w-0 bg-transparent text-xs outline-none placeholder:text-zinc-400"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            step(e.shiftKey ? -1 : 1);
          }
          if (e.key === "Escape") setQuery("");
        }}
        placeholder={placeholder}
        aria-label={placeholder}
      />
      {query.trim().length >= 2 && (
        <>
          <span className="timestamp shrink-0 text-zinc-500">{count ? `${current + 1}/${count}` : "0"}</span>
          <button type="button" className="icon-btn h-5 w-5" onClick={() => step(-1)} disabled={!count} title="Anterior (Mayús+Intro)">
            <ChevronUp className="h-3.5 w-3.5" />
          </button>
          <button type="button" className="icon-btn h-5 w-5" onClick={() => step(1)} disabled={!count} title="Siguiente (Intro)">
            <ChevronDown className="h-3.5 w-3.5" />
          </button>
          <button type="button" className="icon-btn h-5 w-5" onClick={() => setQuery("")} title="Borrar">
            <X className="h-3 w-3" />
          </button>
        </>
      )}
    </div>
  );
}

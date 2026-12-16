import { useCallback, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { Check, Copy, Download } from "lucide-react";
import { formatTauriError, saveChatExport } from "../../lib/tauri";
import { useClickOutside } from "../library/SessionDetailPane";

export interface ChatLine {
  role: string;
  content: string;
  createdAt?: string;
  /** Sources of a library answer, shown under it. */
  sources?: string[];
}

type Format = "markdown" | "txt" | "json";
const FORMATS: { id: Format; label: string; ext: string }[] = [
  { id: "markdown", label: "Markdown (.md)", ext: "md" },
  { id: "txt", label: "Texto (.txt)", ext: "txt" },
  { id: "json", label: "JSON (.json)", ext: "json" },
];

const who = (role: string) => (role === "user" ? "Pregunta" : "Respuesta");
const when = (iso?: string) => (iso ? new Date(iso).toLocaleString("es-ES", { dateStyle: "short", timeStyle: "short" }) : "");

/** Markdown without the formatting marks, for the plain-text export. */
function plain(md: string): string {
  return md
    .replace(/```[a-z]*\n?/gi, "")
    .replace(/\*\*(.+?)\*\*/g, "$1")
    .replace(/__(.+?)__/g, "$1")
    .replace(/(^|\s)[*_](\S.*?)[*_](?=\s|$)/g, "$1$2")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/^\s*[-*]\s+/gm, "• ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1");
}

export function renderChat(title: string, lines: ChatLine[], format: Format): string {
  if (format === "json") {
    return JSON.stringify({ title, exportedAt: new Date().toISOString(), messages: lines }, null, 2);
  }
  const md = format === "markdown";
  let out = md ? `# ${title}\n\n` : `${title}\n${"=".repeat(Math.min(title.length, 60))}\n\n`;
  for (const l of lines) {
    const head = `${who(l.role)}${l.createdAt ? ` · ${when(l.createdAt)}` : ""}`;
    out += md ? `### ${head}\n\n${l.content.trim()}\n\n` : `${head}\n${plain(l.content).trim()}\n\n`;
    if (l.sources && l.sources.length > 0) {
      out += md ? `_Fuentes: ${l.sources.join(", ")}_\n\n` : `Fuentes: ${l.sources.join(", ")}\n\n`;
    }
  }
  return out.trimEnd() + "\n";
}

/** Copies one answer (as Markdown, so it pastes with its format where supported). */
export function CopyMessageButton({ content }: { content: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="icon-btn h-6 w-6 opacity-60 hover:opacity-100"
      title="Copiar esta respuesta"
      aria-label="Copiar esta respuesta"
      onClick={() =>
        void navigator.clipboard.writeText(content.trim()).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        })
      }
    >
      {done ? <Check className="h-3.5 w-3.5 text-emerald-600" /> : <Copy className="h-3.5 w-3.5" />}
    </button>
  );
}

/** «Exportar» menu for a whole chat, the same as the one for generated documents. */
export function ChatExportMenu({ title, lines, disabled }: { title: string; lines: ChatLine[]; disabled?: boolean }) {
  const [open, setOpen] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);

  const run = async (fmt: (typeof FORMATS)[number], mode: "save" | "copy") => {
    setOpen(false);
    const text = renderChat(title, lines, fmt.id);
    try {
      if (mode === "copy") {
        await navigator.clipboard.writeText(text);
        setMsg("Copiado");
      } else {
        const path = await save({
          title: "Guardar la conversación",
          defaultPath: `${title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "conversacion"}.${fmt.ext}`,
          filters: [{ name: fmt.label, extensions: [fmt.ext] }],
        });
        if (!path) return;
        await saveChatExport(path, text);
        setMsg("Guardado");
      }
    } catch (err) {
      setMsg(formatTauriError(err));
    }
    setTimeout(() => setMsg(null), 2500);
  };

  return (
    <div ref={ref} className="relative">
      <button type="button" className="btn btn-ghost btn-sm" disabled={disabled} onClick={() => setOpen((v) => !v)} title="Guardar o copiar toda la conversación">
        <Download className="h-3.5 w-3.5" />
        {msg ?? "Exportar"}
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 w-56 overflow-hidden rounded-md border border-zinc-200 bg-white py-1.5 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {FORMATS.map((f) => (
            <div key={f.id} className="flex items-center gap-1 px-1">
              <button type="button" className="flex-1 rounded px-2 py-1.5 text-left text-[13px] hover:bg-zinc-100 dark:hover:bg-zinc-800" onClick={() => void run(f, "save")}>
                {f.label}
              </button>
              <button type="button" className="icon-btn" title="Copiar" onClick={() => void run(f, "copy")}>
                <Copy className="h-3.5 w-3.5" />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

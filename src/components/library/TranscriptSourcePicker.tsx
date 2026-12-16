import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ClipboardPaste, FileText, Upload } from "lucide-react";
import {
  formatTauriError,
  previewTranscriptFile,
  previewTranscriptText,
  TRANSCRIPT_EXTENSIONS,
  type TranscriptInput,
  type TranscriptPreview,
} from "../../lib/tauri";
import { formatDuration, formatShortClock } from "../../lib/format";
import { Banner, Segmented, Spinner } from "../ui/primitives";

const SOURCE_NAME: Record<string, string> = {
  teams: "Teams",
  pasted: "Texto pegado",
  docx: "Word",
  md: "Markdown",
  txt: "Texto",
  vtt: "VTT",
  srt: "SRT",
};

/**
 * Chooses a transcript from another tool: a file (VTT, SRT, TXT, MD, DOCX) or pasted
 * text. Shows what was understood (speakers, times, a few lines) before anything is
 * saved, so a wrong file is noticed at once.
 */
export function TranscriptSourcePicker({
  onChange,
  disabled = false,
}: {
  /** The chosen input, or null while there is nothing valid. */
  onChange: (input: TranscriptInput | null, preview: TranscriptPreview | null) => void;
  disabled?: boolean;
}) {
  const [mode, setMode] = useState<"file" | "paste">("file");
  const [path, setPath] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<TranscriptPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Pasted text is read again shortly after the user stops typing.
  useEffect(() => {
    if (mode !== "paste") return;
    if (!text.trim()) {
      setPreview(null);
      onChange(null, null);
      return;
    }
    const t = setTimeout(() => {
      previewTranscriptText(text)
        .then((p) => {
          setPreview(p);
          setError(null);
          onChange(p.parsed.lines.length ? { text } : null, p);
        })
        .catch((e) => setError(formatTauriError(e)));
    }, 350);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text, mode]);

  const pick = async () => {
    const picked = await open({
      multiple: false,
      directory: false,
      title: "Elegir la transcripción (Teams, Zoom, subtítulos, texto o Word)",
      filters: [{ name: "Transcripciones", extensions: TRANSCRIPT_EXTENSIONS }],
    });
    const file = typeof picked === "string" ? picked : null;
    if (!file) return;
    setPath(file);
    setLoading(true);
    setError(null);
    try {
      const p = await previewTranscriptFile(file);
      setPreview(p);
      onChange(p.parsed.lines.length ? { path: file } : null, p);
    } catch (e) {
      setPreview(null);
      setError(formatTauriError(e));
      onChange(null, null);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="space-y-2">
      <Segmented
        value={mode}
        onChange={(m) => {
          setMode(m);
          setPreview(null);
          setError(null);
          onChange(null, null);
        }}
        options={[
          { value: "file", label: "Archivo" },
          { value: "paste", label: "Pegar texto" },
        ]}
      />
      {mode === "file" ? (
        <div className="flex items-center gap-2">
          <button type="button" className="btn btn-sm" onClick={() => void pick()} disabled={disabled || loading}>
            {loading ? <Spinner /> : <Upload className="h-3.5 w-3.5" />}
            Elegir archivo…
          </button>
          <span className="min-w-0 truncate text-xs text-zinc-500" title={path ?? ""}>
            {path ? path.split(/[\\/]/).pop() : "VTT o Word de Teams, SRT, TXT o Markdown"}
          </span>
        </div>
      ) : (
        <textarea
          className="input min-h-28 resize-y font-mono text-xs"
          placeholder={"Pega aquí la transcripción. Por ejemplo, desde Teams:\nAna López   0:03\nBuenos días a todos…"}
          value={text}
          disabled={disabled}
          onChange={(e) => setText(e.target.value)}
          aria-label="Texto de la transcripción"
        />
      )}
      {error && <Banner tone="error">{error}</Banner>}
      {preview && <PreviewCard preview={preview} />}
    </div>
  );
}

function PreviewCard({ preview }: { preview: TranscriptPreview }) {
  const p = preview.parsed;
  return (
    <div className="space-y-1.5 rounded-md border border-zinc-200 bg-zinc-50 p-2.5 text-xs dark:border-zinc-800 dark:bg-zinc-950/40">
      <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-zinc-600 dark:text-zinc-300">
        <span className="inline-flex items-center gap-1 font-medium">
          {preview.source === "pasted" ? <ClipboardPaste className="h-3.5 w-3.5" /> : <FileText className="h-3.5 w-3.5" />}
          {SOURCE_NAME[preview.source] ?? preview.source.toUpperCase()}
        </span>
        <span>{p.lines.length} intervenciones</span>
        <span>{p.words.toLocaleString("es-ES")} palabras</span>
        {preview.durationMs ? <span>{formatDuration(preview.durationMs)}</span> : null}
        <span>{p.hasTimes ? "con tiempos" : "sin tiempos"}</span>
      </p>
      {p.speakers.length > 0 && (
        <p className="text-zinc-600 dark:text-zinc-300">
          Hablantes: <span className="font-medium">{p.speakers.slice(0, 8).join(", ")}</span>
          {p.speakers.length > 8 ? ` y ${p.speakers.length - 8} más` : ""}
        </p>
      )}
      <ul className="space-y-0.5 border-t border-zinc-200 pt-1.5 dark:border-zinc-800">
        {preview.sample.map((l, i) => (
          <li key={i} className="truncate text-zinc-500">
            {l.startMs != null && p.hasTimes && <span className="timestamp mr-1.5">{formatShortClock(l.startMs)}</span>}
            {l.speaker && <span className="mr-1 font-semibold text-zinc-700 dark:text-zinc-200">{l.speaker}:</span>}
            {l.text}
          </li>
        ))}
      </ul>
      {preview.warnings.map((w) => (
        <p key={w} className="text-[11px] text-amber-700 dark:text-amber-300">
          {w}
        </p>
      ))}
    </div>
  );
}

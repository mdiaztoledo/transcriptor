import { useCallback, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ChevronDown, FileAudio, FileText, FileVideo, Upload } from "lucide-react";
import { useClickOutside } from "../library/SessionDetailPane";
import { NewSessionDialog } from "../library/NewSessionDialog";
import { ImportDialog } from "./ImportDialog";

export const AUDIO_EXTENSIONS = ["mp3", "wav", "m4a", "m4b", "aac", "ogg", "oga", "opus", "flac", "aif", "aiff", "caf", "wma"];
export const VIDEO_EXTENSIONS = ["mp4", "mov", "mkv", "webm", "3gp"];

type Kind = "audio" | "video" | "transcript";

const KINDS: { kind: Kind; label: string; hint: string; icon: typeof FileAudio }[] = [
  { kind: "audio", label: "Audio", hint: "MP3, M4A, WAV, OGG, FLAC… Se transcribe o se guarda para después.", icon: FileAudio },
  { kind: "video", label: "Vídeo", hint: "MP4, MOV, MKV, WebM. Se usa su audio (el vídeo no se guarda).", icon: FileVideo },
  { kind: "transcript", label: "Transcripción", hint: "De Teams, Zoom… (VTT, Word, SRT, TXT o Markdown): crea una sesión con ese texto.", icon: FileText },
];

/**
 * One entry point for everything that comes from a file: audio, video or a transcript
 * made elsewhere. Each kind then opens its own dialog with its own options.
 */
export function ImportFromFileButton({
  disabled,
  canTranscribe,
  vadInstalled,
  diarizationReady,
  onImported,
}: {
  disabled?: boolean;
  canTranscribe: boolean;
  vadInstalled: boolean;
  diarizationReady: boolean;
  /** Sessions created by an audio/video import. */
  onImported: (created: string[]) => void;
}) {
  const [open_, setOpen] = useState(false);
  const [media, setMedia] = useState<string[] | null>(null);
  const [transcript, setTranscript] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open_);

  const choose = async (kind: Kind) => {
    setOpen(false);
    if (kind === "transcript") {
      setTranscript(true);
      return;
    }
    const exts = kind === "audio" ? AUDIO_EXTENSIONS : VIDEO_EXTENSIONS;
    const picked = await open({
      multiple: true,
      directory: false,
      title: kind === "audio" ? "Elegir archivos de audio" : "Elegir archivos de vídeo",
      filters: [{ name: kind === "audio" ? "Audio" : "Vídeo", extensions: exts }],
    });
    const files = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    if (files.length > 0) setMedia(files);
  };

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        disabled={disabled}
        aria-expanded={open_}
        className="btn w-full"
        title="Audio, vídeo o una transcripción hecha con otra herramienta"
      >
        <Upload className="h-3.5 w-3.5" />
        Importar desde archivo…
        <ChevronDown className={`ml-auto h-3.5 w-3.5 transition-transform ${open_ ? "rotate-180" : ""}`} />
      </button>
      {open_ && (
        <div className="absolute bottom-full left-0 z-30 mb-1 w-full overflow-hidden rounded-md border border-zinc-200 bg-white py-1 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {KINDS.map(({ kind, label, hint, icon: Icon }) => (
            <button
              key={kind}
              type="button"
              onClick={() => void choose(kind)}
              className="flex w-full items-start gap-2 px-3 py-2 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800"
            >
              <Icon className="mt-0.5 h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
              <span>
                <span className="block text-[13px] font-medium">{label}</span>
                <span className="block text-[11px] leading-snug text-zinc-500">{hint}</span>
              </span>
            </button>
          ))}
        </div>
      )}
      {media && (
        <ImportDialog
          files={media}
          transcribe={canTranscribe}
          vadInstalled={vadInstalled}
          diarizationReady={diarizationReady}
          onClose={(created) => {
            setMedia(null);
            onImported(created);
          }}
        />
      )}
      {transcript && <NewSessionDialog fromTranscript onClose={() => setTranscript(false)} />}
    </div>
  );
}

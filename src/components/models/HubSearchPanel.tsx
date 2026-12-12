import { useEffect, useState } from "react";
import { Download, ExternalLink, Search } from "lucide-react";
import { addHubModel, formatTauriError, listHubFiles, searchHubModels } from "../../lib/tauri";
import { formatBytes } from "../../lib/format";
import { useAppStore } from "../../stores/useAppStore";
import { useModelsStore } from "../../stores/useModelsStore";
import type { HubFile, HubRepoHit } from "../../types";
import { Banner, Spinner } from "../ui/primitives";

/** Quantizations that are a good default balance of size and quality. */
const RECOMMENDED_QUANTS = ["Q4_K_M", "UD-Q4_K_M", "UD-Q4_K_XL", "Q4_K_S", "IQ4_XS"];

function formatCount(n: number) {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)} M`;
  if (n >= 1_000) return `${Math.round(n / 1_000)} k`;
  return String(n);
}

export function HubSearchPanel() {
  const ramMb = useAppStore((s) => s.systemStatus?.hardware.totalRamMb ?? 0);
  const { loadCatalog, startDownload } = useModelsStore();
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<HubRepoHit[]>([]);
  const [searching, setSearching] = useState(false);
  const [repo, setRepo] = useState<string | null>(null);
  const [files, setFiles] = useState<HubFile[]>([]);
  const [loadingFiles, setLoadingFiles] = useState(false);
  const [adding, setAdding] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Debounced search.
  useEffect(() => {
    const q = query.trim();
    if (q.length < 2) {
      setResults([]);
      return;
    }
    const t = setTimeout(() => {
      setSearching(true);
      setError(null);
      searchHubModels(q)
        .then(setResults)
        .catch((err) => setError(formatTauriError(err)))
        .finally(() => setSearching(false));
    }, 400);
    return () => clearTimeout(t);
  }, [query]);

  const openRepo = (id: string) => {
    setRepo(id);
    setFiles([]);
    setLoadingFiles(true);
    setError(null);
    listHubFiles(id)
      .then(setFiles)
      .catch((err) => setError(formatTauriError(err)))
      .finally(() => setLoadingFiles(false));
  };

  const add = async (file: HubFile) => {
    if (!repo) return;
    setAdding(file.path);
    setError(null);
    try {
      const models = await addHubModel(repo, file);
      const added = models.find((m) => m.url.endsWith(`/${file.path}`) && m.url.includes(repo));
      await loadCatalog();
      if (added) void startDownload(added.id);
    } catch (err) {
      setError(formatTauriError(err));
    } finally {
      setAdding(null);
    }
  };

  const fits = (bytes: number) => ramMb === 0 || bytes / (1024 * 1024) + 1500 < ramMb * 0.85;

  return (
    <section className="panel overflow-hidden">
      <div className="border-b border-zinc-200 px-4 py-2.5 dark:border-zinc-800">
        <h2 className="text-[13px] font-semibold">Buscar en Hugging Face</h2>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Cualquier modelo en formato GGUF. Elige un archivo «Q4_K_M» si no sabes cuál: buen equilibrio entre tamaño y calidad.
        </p>
      </div>
      <div className="space-y-3 p-4">
        <div className="relative">
          <Search className="pointer-events-none absolute top-2 left-2.5 h-4 w-4 text-zinc-400" />
          <input
            className="input pl-8"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Ej. qwen, gemma, mistral, llama…"
          />
          {searching && <Spinner className="absolute top-2 right-2.5 h-4 w-4 text-zinc-400" />}
        </div>
        {error && (
          <Banner tone="error" onClose={() => setError(null)}>
            {error}
          </Banner>
        )}

        {results.length > 0 && (
          <div className="grid gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)]">
            <div className="max-h-80 overflow-y-auto rounded-md border border-zinc-200 dark:border-zinc-800">
              {results.map((r) => (
                <button
                  key={r.id}
                  type="button"
                  onClick={() => openRepo(r.id)}
                  className={`flex w-full items-center gap-2 border-b border-zinc-100 px-3 py-2 text-left last:border-b-0 hover:bg-zinc-50 dark:border-zinc-800 dark:hover:bg-zinc-800/60 ${
                    repo === r.id ? "bg-accent-50 dark:bg-accent-950/50" : ""
                  }`}
                >
                  <span className="min-w-0 flex-1 truncate text-[13px]">{r.id}</span>
                  <span className="shrink-0 text-[11px] text-zinc-400" title="Descargas">
                    {formatCount(r.downloads)}
                  </span>
                </button>
              ))}
            </div>
            <div className="rounded-md border border-zinc-200 dark:border-zinc-800">
              {!repo ? (
                <p className="p-4 text-center text-xs text-zinc-500">Elige un repositorio para ver sus archivos.</p>
              ) : loadingFiles ? (
                <div className="flex justify-center p-6">
                  <Spinner className="h-5 w-5 text-zinc-400" />
                </div>
              ) : files.length === 0 ? (
                <p className="p-4 text-center text-xs text-zinc-500">
                  No hay archivos GGUF de un solo fichero en este repositorio.
                </p>
              ) : (
                <>
                  <div className="flex items-center gap-2 border-b border-zinc-100 px-3 py-2 text-xs dark:border-zinc-800">
                    <span className="min-w-0 flex-1 truncate font-semibold">{repo}</span>
                    <a
                      href={`https://huggingface.co/${repo}`}
                      target="_blank"
                      rel="noreferrer"
                      className="icon-btn h-6 w-6"
                      title="Ver la ficha del modelo"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                    </a>
                  </div>
                  <div className="max-h-72 overflow-y-auto">
                    {files.map((f) => {
                      const recommended = RECOMMENDED_QUANTS.includes(f.quant.toUpperCase());
                      const ok = fits(f.sizeBytes);
                      return (
                        <div key={f.path} className="flex items-center gap-2 border-b border-zinc-100 px-3 py-1.5 last:border-b-0 dark:border-zinc-800">
                          <span className="w-24 shrink-0 font-mono text-[11px] font-semibold">{f.quant}</span>
                          <span className="w-16 shrink-0 text-right text-[11px] text-zinc-500">{formatBytes(f.sizeBytes)}</span>
                          <span className="min-w-0 flex-1 truncate text-[11px]">
                            {recommended && <span className="mr-1.5 text-emerald-700 dark:text-emerald-400">recomendado</span>}
                            {!ok && <span className="text-amber-700 dark:text-amber-400">puede no caber en memoria</span>}
                          </span>
                          <button type="button" className="btn btn-sm" disabled={adding !== null} onClick={() => void add(f)}>
                            {adding === f.path ? <Spinner /> : <Download className="h-3.5 w-3.5" />}
                            Descargar
                          </button>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}
            </div>
          </div>
        )}
        <p className="text-[11px] text-zinc-500">
          Los modelos añadidos aparecen en la lista de arriba y se verifican con su SHA-256 al terminar la descarga. Algunos modelos muy nuevos pueden necesitar una versión más reciente del motor.
        </p>
      </div>
    </section>
  );
}

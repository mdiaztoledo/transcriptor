import { Download, ExternalLink, Loader2, RefreshCw, RotateCw } from "lucide-react";
import { formatBytes } from "../../lib/format";
import { describeCheckTime, useUpdateStore } from "../../stores/useUpdateStore";
import { Banner } from "../ui/primitives";
import { MarkdownRenderer } from "../ai/MarkdownRenderer";

/**
 * «Buscar actualizaciones»: compares the running version with the latest release of the
 * project on GitHub and, when there is a newer one, downloads it (checked against its
 * SHA-256) and installs it. The app also looks by itself at every start (silently).
 */
export function UpdatePanel() {
  const { info, step, error, progress, lastCheckedAt, lastCheckAutomatic, check, download, install, clearError } = useUpdateStore();

  const pct = progress && progress.totalBytes > 0 ? Math.min(100, Math.round((progress.downloadedBytes / progress.totalBytes) * 100)) : 0;
  const busy = step === "checking" || step === "downloading" || step === "installing";
  const upToDate = info && !info.isNewer;

  return (
    <section className="panel">
      <div className="grid grid-cols-1 items-center gap-x-6 gap-y-2 border-b border-zinc-100 px-4 py-3 sm:grid-cols-[1fr_auto] dark:border-zinc-800">
        <div className="min-w-0">
          <p className="text-[13px] font-medium">Actualizaciones</p>
          <p className="mt-0.5 text-xs leading-snug text-zinc-500 dark:text-zinc-400">
            Tienes la versión {__APP_VERSION__}. Al abrir Transcriptor se busca solo, sin avisar si no hay nada nuevo.{" "}
            <span data-testid="last-update-check">
              {lastCheckedAt
                ? `Última búsqueda: ${describeCheckTime(lastCheckedAt)}${lastCheckAutomatic ? " (automática)" : ""}.`
                : "Todavía no se ha buscado en esta instalación."}
            </span>
          </p>
        </div>
        <button type="button" className="btn" disabled={busy} onClick={() => void check()}>
          {step === "checking" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
          Buscar actualizaciones
        </button>
      </div>

      <div className="space-y-3 px-4 py-3">
        {error && <Banner tone="error" onClose={clearError}>{error}</Banner>}

        {upToDate && !error && <Banner tone="success">Tienes la última versión ({info.current}).</Banner>}

        {info?.isNewer && (
          <>
            <Banner tone="info">
              <strong>Hay una versión nueva: {info.latest}</strong> (tienes la {info.current}).
              {info.publishedAt && <span className="opacity-70"> Publicada el {new Date(info.publishedAt).toLocaleDateString("es-ES", { day: "numeric", month: "long", year: "numeric" })}.</span>}
            </Banner>

            {info.notes && (
              <div className="max-h-56 overflow-y-auto rounded-md border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-950/40">
                <p className="mb-1.5 text-[11px] font-semibold tracking-wide text-zinc-500 uppercase">Novedades</p>
                <MarkdownRenderer content={info.notes} />
              </div>
            )}

            {step === "downloading" && (
              <div className="space-y-1" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label="Descargando la actualización">
                <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
                  <div className="h-full rounded-full bg-accent-500 transition-[width] duration-150" style={{ width: `${pct}%` }} />
                </div>
                <p className="text-[11px] text-zinc-500">
                  Descargando… {pct}%{progress && progress.totalBytes > 0 ? ` · ${formatBytes(progress.downloadedBytes)} de ${formatBytes(progress.totalBytes)}` : ""}
                </p>
              </div>
            )}

            {step === "ready" && (
              <Banner tone="success">
                Descargada y comprobada. Al instalar, Transcriptor se cierra, se actualiza y vuelve a abrirse. Tus sesiones, ajustes y modelos no se tocan.
              </Banner>
            )}

            <div className="flex flex-wrap items-center gap-2">
              {step === "ready" || step === "installing" ? (
                <button type="button" className="btn btn-primary" disabled={step === "installing"} onClick={() => void install()}>
                  {step === "installing" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RotateCw className="h-3.5 w-3.5" />}
                  Instalar y reiniciar
                </button>
              ) : info.installer ? (
                <button type="button" className="btn btn-primary" disabled={busy} onClick={() => void download()}>
                  {step === "downloading" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Download className="h-3.5 w-3.5" />}
                  Descargar la {info.latest}
                  <span className="font-normal opacity-80">({formatBytes(info.installer.sizeBytes)})</span>
                </button>
              ) : (
                <p className="text-xs text-zinc-500">Esta versión no trae instalador para descargar desde aquí.</p>
              )}
              <a className="btn btn-ghost" href={info.pageUrl} target="_blank" rel="noreferrer">
                <ExternalLink className="h-3.5 w-3.5" /> Ver en GitHub
              </a>
            </div>
          </>
        )}
      </div>
    </section>
  );
}

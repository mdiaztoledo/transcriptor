import { EyeOff, Gauge, MessageSquareText } from "lucide-react";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { usePerformanceStore } from "../../stores/usePerformanceStore";
import { EmptyState } from "../ui/primitives";

/**
 * Shown instead of the live transcript when it is off. Reads only the status (never
 * the text), so nothing here is redrawn as people speak.
 */
export function QuietTranscriptNotice({ performanceMode }: { performanceMode: boolean }) {
  const active = useLiveTranscriptStore((s) => s.status.active);
  const { setPerformanceMode, setLiveText } = usePerformanceStore();
  return (
    <section className="panel flex min-h-0 flex-1 flex-col overflow-hidden">
      <div className="panel-header">
        <div className="panel-title">
          <MessageSquareText className="h-4 w-4 text-zinc-400" />
          Transcripción
        </div>
        {!performanceMode && (
          <button
            type="button"
            onClick={() => setLiveText(true)}
            className="icon-btn text-amber-600 dark:text-amber-400"
            title="Mostrar la transcripción en tiempo real (también en la ventana flotante)"
            aria-label="Mostrar la transcripción en tiempo real"
          >
            <EyeOff className="h-4 w-4" />
          </button>
        )}
      </div>
      <div className="flex min-h-0 flex-1 items-center justify-center">
      <EmptyState
        icon={performanceMode ? Gauge : MessageSquareText}
        title={performanceMode ? "Modo rendimiento" : "Texto en vivo oculto"}
        action={
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => (performanceMode ? setPerformanceMode(false) : setLiveText(true))}
          >
            {performanceMode ? "Salir del modo rendimiento" : "Mostrar el texto en vivo"}
          </button>
        }
      >
        {active
          ? "Se está grabando y transcribiendo con normalidad. El texto no se muestra mientras tanto (así el equipo trabaja menos) y estará completo en la Biblioteca al terminar."
          : "Al grabar, la transcripción se hace igual y se guarda en la Biblioteca, pero no se muestra en directo. El modelo solo trabaja con frases terminadas, sin borradores: el equipo va más desahogado."}
      </EmptyState>
      </div>
    </section>
  );
}

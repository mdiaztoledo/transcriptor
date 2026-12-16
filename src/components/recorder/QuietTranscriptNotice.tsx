import { Gauge, MessageSquareText } from "lucide-react";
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
    <section className="panel flex min-h-0 flex-1 flex-col items-center justify-center">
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
    </section>
  );
}

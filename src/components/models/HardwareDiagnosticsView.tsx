import { RefreshCw } from "lucide-react";
import { formatMemoryMb } from "../../lib/format";
import type { ComputeBackend, ModelCompatibility, SystemStatus } from "../../types";
import { Spinner } from "../ui/primitives";

const BACKEND_LABEL: Record<ComputeBackend, string> = {
  cuda: "NVIDIA CUDA",
  vulkan: "Vulkan",
  directMl: "DirectML",
  cpu: "CPU",
};

const COMPAT: Record<ModelCompatibility, { label: string; cls: string }> = {
  optimal: { label: "Fluido", cls: "text-emerald-700 dark:text-emerald-400" },
  compatible: { label: "Aceptable", cls: "text-amber-700 dark:text-amber-400" },
  limited: { label: "Lento", cls: "text-red-700 dark:text-red-400" },
};

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="min-w-0">
      <p className="text-xs text-zinc-500 dark:text-zinc-400">{label}</p>
      <p className="truncate text-[13px] font-semibold" title={value}>
        {value}
      </p>
      {sub && <p className="truncate text-[11px] text-zinc-500">{sub}</p>}
    </div>
  );
}

export function HardwareDiagnosticsView({
  status,
  refreshing,
  onRefresh,
}: {
  status: SystemStatus;
  refreshing: boolean;
  onRefresh: () => void;
}) {
  const { hardware: hw, database: db } = status;
  const gpu = hw.gpus.find((g) => g.isDedicated) ?? hw.gpus[0];

  return (
    <div className="space-y-4">
      <section className="panel">
        <div className="panel-header">
          <span className="panel-title">Equipo</span>
          <button type="button" className="btn btn-ghost btn-sm" onClick={onRefresh} disabled={refreshing}>
            {refreshing ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
            Volver a analizar
          </button>
        </div>
        <div className="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-4">
          <Stat label="Procesador" value={hw.cpu.brand} sub={`${hw.cpu.physicalCores} núcleos, ${hw.cpu.logicalCores} hilos${hw.cpu.hasAvx2 ? ", AVX2" : ""}`} />
          <Stat label="Memoria" value={formatMemoryMb(hw.totalRamMb)} sub={`${formatMemoryMb(hw.availableRamMb)} libres`} />
          <Stat label="Gráfica" value={gpu?.name ?? "No detectada"} sub={gpu ? `${formatMemoryMb(gpu.vramMb)} de VRAM` : undefined} />
          <Stat
            label="Aceleración"
            value={BACKEND_LABEL[hw.recommendedBackend] ?? "CPU"}
            sub={`Disponibles: ${hw.availableBackends.map((b) => BACKEND_LABEL[b] ?? b).join(", ")}`}
          />
        </div>
      </section>

      <section className="panel overflow-hidden">
        <div className="panel-header">
          <span className="panel-title">Qué modelos van bien en este equipo</span>
        </div>
        <table className="w-full text-left text-[13px]">
          <thead>
            <tr className="border-b border-zinc-200 text-xs text-zinc-500 dark:border-zinc-800">
              <th className="px-4 py-2 font-medium">Modelo</th>
              <th className="px-4 py-2 font-medium">Español</th>
              <th className="px-4 py-2 font-medium">Memoria</th>
              <th className="px-4 py-2 font-medium">En tiempo real</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-zinc-100 dark:divide-zinc-800">
            {hw.recommendations.map((r) => (
              <tr key={r.id} title={r.reason}>
                <td className="px-4 py-2 font-medium">{r.name}</td>
                <td className="px-4 py-2 text-zinc-600 dark:text-zinc-300">{r.spanishQuality}</td>
                <td className="px-4 py-2 text-xs text-zinc-500">
                  {formatMemoryMb(r.estimatedRamMb)} RAM
                  {r.estimatedVramMb > 0 ? `, ${formatMemoryMb(r.estimatedVramMb)} VRAM` : ""}
                </td>
                <td className={`px-4 py-2 font-medium ${COMPAT[r.compatibility].cls}`}>{COMPAT[r.compatibility].label}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>

      <section className="panel">
        <div className="panel-header">
          <span className="panel-title">Base de datos</span>
        </div>
        <div className="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-4">
          <Stat label="SQLite" value={db.sqliteVersion} sub={`Modo ${db.journalMode.toUpperCase()}`} />
          <Stat label="Búsqueda de texto" value={db.fts5Enabled ? "Activa (FTS5)" : "No disponible"} />
          <Stat label="Búsqueda vectorial" value={db.vecEnabled ? `Activa (sqlite-vec ${db.vecVersion ?? ""})` : "No disponible"} />
          <Stat label="Esquema" value={`Versión ${db.schemaVersion}`} />
        </div>
        <p className="border-t border-zinc-100 px-4 py-2 font-mono text-[11px] break-all text-zinc-500 dark:border-zinc-800">{db.dbPath}</p>
      </section>

      <p className="text-center text-[11px] text-zinc-400">Transcriptor {status.appVersion}</p>
    </div>
  );
}

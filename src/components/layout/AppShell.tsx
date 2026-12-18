import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import {
  Bot,
  Boxes,
  Library,
  Mic,
  Monitor,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Gauge,
  ListChecks,
  Minimize2,
  PictureInPicture2,
  Settings,
  Sun,
} from "lucide-react";
import { enterOverlayMode, formatTauriError } from "../../lib/tauri";
import { formatShortClock } from "../../lib/format";
import { useNativeEventBridge } from "../../lib/eventBridge";
import { useAppStore } from "../../stores/useAppStore";
import { activitySummary, startActivityWatch, useActivityStore } from "../../stores/useActivityStore";
import { useJobsStore } from "../../stores/useJobsStore";
import { useUpdateStore } from "../../stores/useUpdateStore";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { applyPerformanceSettings, enterCompactMode } from "../../lib/viewModes";
import type { AppSection, ThemePreference } from "../../types";

interface NavItem {
  id: AppSection;
  label: string;
  icon: typeof Mic;
}

const NAV_ITEMS: NavItem[] = [
  { id: "recorder", label: "Grabar", icon: Mic },
  { id: "library", label: "Biblioteca", icon: Library },
  { id: "ai", label: "Asistente IA", icon: Bot },
  { id: "models", label: "Modelos", icon: Boxes },
  { id: "activity", label: "Actividad", icon: ListChecks },
];

const THEME_CYCLE: Record<ThemePreference, { next: ThemePreference; label: string; icon: typeof Sun }> = {
  system: { next: "light", label: "Tema: sistema", icon: Monitor },
  light: { next: "dark", label: "Tema: claro", icon: Sun },
  dark: { next: "system", label: "Tema: oscuro", icon: Moon },
};

/** Ticks once per second while a live session runs, for the elapsed timer. */
function useElapsedMs(active: boolean, baseMs: number, paused: boolean) {
  const [now, setNow] = useState(() => Date.now());
  const [anchor, setAnchor] = useState(() => ({ base: baseMs, at: Date.now() }));

  useEffect(() => {
    setAnchor({ base: baseMs, at: Date.now() });
  }, [baseMs]);

  useEffect(() => {
    if (!active || paused) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [active, paused]);

  if (!active) return 0;
  return paused ? anchor.base : anchor.base + Math.max(0, now - anchor.at);
}

/** Slim notice shown only when the automatic search found a newer version. */
function UpdateNotice() {
  const info = useUpdateStore((s) => s.info);
  const dismissed = useUpdateStore((s) => s.dismissedVersion);
  const dismiss = useUpdateStore((s) => s.dismiss);
  const section = useAppStore((s) => s.activeSection);
  const tab = useAppStore((s) => s.settingsTab);
  const open = useAppStore((s) => s.setActiveSection);
  const setTab = useAppStore((s) => s.setSettingsTab);
  if (!info?.isNewer || dismissed === info.latest) return null;
  // Already looking at the update panel: the notice would be redundant.
  if (section === "settings" && tab === "general") return null;
  return (
    <div role="status" className="flex shrink-0 items-center gap-2 border-b border-accent-200 bg-accent-50 px-4 py-1.5 text-xs text-accent-900 dark:border-accent-900 dark:bg-accent-950/50 dark:text-accent-100">
      <span className="min-w-0 flex-1 truncate">
        Hay una versión nueva de Transcriptor: <strong>{info.latest}</strong> (tienes la {info.current}).
      </span>
      <button
        type="button"
        className="btn btn-primary btn-sm"
        onClick={() => {
          setTab("general");
          open("settings");
        }}
      >
        Ver actualización
      </button>
      <button type="button" className="btn btn-ghost btn-sm" onClick={dismiss}>
        Más tarde
      </button>
    </div>
  );
}

export function AppShell({ children }: { children: ReactNode }) {
  const {
    activeSection,
    navCollapsed,
    theme,
    setActiveSection,
    toggleNav,
    setTheme,
  } = useAppStore();
  const liveStatus = useLiveTranscriptStore((s) => s.status);
  const activity = useActivityStore((s) => s);
  const activitySum = activitySummary(activity);
  const runningJob = useJobsStore((s) => (activitySum.running ? s.jobs[activitySum.running.id] : undefined));
  useEffect(() => startActivityWatch(), []);
  const [perfApplied, setPerfApplied] = useState(false);
  const refreshLiveStatus = useLiveTranscriptStore((s) => s.refreshStatus);
  const [overlayError, setOverlayError] = useState<string | null>(null);

  useNativeEventBridge();

  // Keep elapsed time / pause state in sync while recording (cheap status call).
  useEffect(() => {
    if (!liveStatus.active) return;
    const t = setInterval(() => {
      // Nobody is looking (window in the tray or minimised): nothing to refresh.
      if (!document.hidden) void refreshLiveStatus();
    }, 2000);
    return () => clearInterval(t);
  }, [liveStatus.active, refreshLiveStatus]);

  const elapsed = useElapsedMs(liveStatus.active, liveStatus.elapsedMs, liveStatus.paused);

  useEffect(() => {
    const root = document.documentElement;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      root.classList.toggle("dark", theme === "dark" || (theme === "system" && media.matches));
    };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme]);

  const themeMeta = THEME_CYCLE[theme];
  const ThemeIcon = themeMeta.icon;

  const navButton = (item: NavItem) => {
    const Icon = item.icon;
    const active = activeSection === item.id;
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => setActiveSection(item.id)}
        title={navCollapsed ? item.label : undefined}
        aria-current={active ? "page" : undefined}
        className={`relative flex h-9 w-full items-center gap-2.5 rounded-md text-[13px] transition-colors ${
          navCollapsed ? "justify-center px-0" : "px-2.5"
        } ${
          active
            ? "bg-zinc-200/70 font-semibold text-zinc-900 dark:bg-zinc-800 dark:text-zinc-50"
            : "text-zinc-600 hover:bg-zinc-200/50 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100"
        }`}
      >
        {active && (
          <span className="absolute top-2 bottom-2 left-0 w-[3px] rounded-full bg-accent-600 dark:bg-accent-400" />
        )}
        <Icon className="h-4 w-4 shrink-0" />
        {!navCollapsed && <span className="truncate">{item.label}</span>}
        {item.id === "activity" && activitySum.count > 0 && (
          <span className={`${navCollapsed ? "absolute top-1 right-1" : "ml-auto"} flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full bg-accent-600 px-1 text-[10px] font-semibold text-white`}>
            {activitySum.count}
          </span>
        )}
        {item.id === "recorder" && liveStatus.active && (
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              navCollapsed ? "absolute top-1.5 right-1.5" : "ml-auto"
            } ${liveStatus.paused ? "bg-amber-500" : "animate-pulse bg-red-600"}`}
          />
        )}
      </button>
    );
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden">
      <aside
        className={`flex shrink-0 flex-col border-r border-zinc-200 bg-zinc-50 py-2 transition-[width] duration-150 dark:border-zinc-800 dark:bg-zinc-900/60 ${
          navCollapsed ? "w-14 px-2" : "w-48 px-2"
        }`}
      >
        <div className={`mb-3 flex h-9 items-center ${navCollapsed ? "justify-center" : "justify-between pl-2"}`}>
          {!navCollapsed && (
            <span className="timestamp text-[12px] font-medium text-zinc-500 dark:text-zinc-400" title={`Transcriptor ${__APP_VERSION__}`}>
              v{__APP_VERSION__}
            </span>
          )}
          <button
            type="button"
            onClick={toggleNav}
            className="icon-btn"
            title={navCollapsed ? "Expandir menú" : "Contraer menú"}
          >
            {navCollapsed ? <PanelLeftOpen className="h-4 w-4" /> : <PanelLeftClose className="h-4 w-4" />}
          </button>
        </div>

        <nav className="flex flex-col gap-0.5">{NAV_ITEMS.map(navButton)}</nav>

        <div className="mt-auto flex flex-col gap-0.5">
          {liveStatus.active && (
            <button
              type="button"
              onClick={() => setActiveSection("recorder")}
              title="Ir a la grabación en curso"
              className={`mb-2 flex items-center gap-2 rounded-md border px-2 py-1.5 text-left text-xs font-semibold ${
                navCollapsed ? "justify-center" : ""
              } ${
                liveStatus.paused
                  ? "border-amber-300 bg-amber-50 text-amber-800 dark:border-amber-800 dark:bg-amber-950/50 dark:text-amber-200"
                  : "border-red-300 bg-red-50 text-red-700 dark:border-red-900 dark:bg-red-950/50 dark:text-red-200"
              }`}
            >
              <span
                className={`h-2 w-2 shrink-0 rounded-full ${
                  liveStatus.paused ? "bg-amber-500" : "animate-pulse bg-red-600"
                }`}
              />
              {!navCollapsed && (
                <>
                  <span>{liveStatus.paused ? "En pausa" : "Transcribiendo"}</span>
                  <span className="timestamp ml-auto">{formatShortClock(elapsed)}</span>
                </>
              )}
            </button>
          )}

          {activitySum.count > 0 && (
            <button
              type="button"
              onClick={() => setActiveSection("activity")}
              title="Ver las transcripciones en curso y en cola"
              className={`mb-1 flex flex-col gap-1 rounded-md border border-zinc-200 px-2 py-1.5 text-left text-[11px] text-zinc-600 hover:bg-zinc-200/50 dark:border-zinc-800 dark:text-zinc-300 dark:hover:bg-zinc-800/60 ${navCollapsed ? "items-center" : ""}`}
            >
              {navCollapsed ? (
                <span className="font-semibold">{activitySum.count}</span>
              ) : (
                <>
                  <span className="flex items-center justify-between gap-2">
                    <span className="truncate">
                      {activity.paused ? "Cola en pausa" : activitySum.running ? "Transcribiendo" : "En cola"}
                    </span>
                    <span className="font-semibold tabular-nums">{activitySum.count}</span>
                  </span>
                  {activitySum.running && !activity.paused && (
                    <span className="block h-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
                      <span
                        className="block h-full rounded-full bg-accent-500 transition-[width] duration-500"
                        style={{ width: `${Math.round((runningJob?.fraction ?? 0) * 100)}%` }}
                      />
                    </span>
                  )}
                </>
              )}
            </button>
          )}

          {overlayError && !navCollapsed && (
            <p className="mb-1 px-1 text-[11px] text-red-600 dark:text-red-400">{overlayError}</p>
          )}

          <button
            type="button"
            onClick={() => {
              setOverlayError(null);
              enterOverlayMode().catch((err) => setOverlayError(formatTauriError(err)));
            }}
            title="Modo flotante: una ventana pequeña siempre visible con los subtítulos y los controles; esta se oculta en la bandeja. Vuelves con el botón ⤢ de la flotante o desde el icono de la bandeja."
            className={`flex h-8 items-center gap-2.5 rounded-md text-[13px] text-zinc-600 hover:bg-zinc-200/50 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100 ${
              navCollapsed ? "justify-center" : "px-2.5"
            }`}
          >
            <PictureInPicture2 className="h-4 w-4 shrink-0" />
            {!navCollapsed && <span className="truncate">Modo flotante</span>}
          </button>

          <button
            type="button"
            onClick={() => {
              setOverlayError(null);
              enterCompactMode().catch((err) => setOverlayError(formatTauriError(err)));
            }}
            title="Modo compacto: oculta el texto y los canales de audio y pasa a la ventana flotante como una pequeña botonera. Desde ella vuelves a la vista que tenías."
            className={`flex h-8 items-center gap-2.5 rounded-md text-[13px] text-zinc-600 hover:bg-zinc-200/50 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100 ${
              navCollapsed ? "justify-center" : "px-2.5"
            }`}
          >
            <Minimize2 className="h-4 w-4 shrink-0" />
            {!navCollapsed && <span className="truncate">Modo compacto</span>}
          </button>

          <button
            type="button"
            onClick={() => {
              applyPerformanceSettings();
              setPerfApplied(true);
              setTimeout(() => setPerfApplied(false), 2500);
            }}
            title="Modo rendimiento: pone los ajustes más ligeros para el equipo, sin cambiar de ventana: el texto oculto al grabar y los canales de audio ocultos. Puedes volver a cambiarlos cuando quieras."
            className={`flex h-8 items-center gap-2.5 rounded-md text-[13px] text-zinc-600 hover:bg-zinc-200/50 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100 ${
              navCollapsed ? "justify-center" : "px-2.5"
            }`}
          >
            <Gauge className="h-4 w-4 shrink-0" />
            {!navCollapsed && <span className="truncate">{perfApplied ? "Ajustes aplicados" : "Modo rendimiento"}</span>}
          </button>

          <button
            type="button"
            onClick={() => setTheme(themeMeta.next)}
            title={`${themeMeta.label} (clic para cambiar)`}
            className={`flex h-8 items-center gap-2.5 rounded-md text-[13px] text-zinc-600 hover:bg-zinc-200/50 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100 ${
              navCollapsed ? "justify-center" : "px-2.5"
            }`}
          >
            <ThemeIcon className="h-4 w-4 shrink-0" />
            {!navCollapsed && themeMeta.label}
          </button>

          {navButton({ id: "settings", label: "Ajustes", icon: Settings })}
        </div>
      </aside>

      <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <UpdateNotice />
        {children}
      </main>
    </div>
  );
}

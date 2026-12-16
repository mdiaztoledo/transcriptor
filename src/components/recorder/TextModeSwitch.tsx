import { Captions, Eye, EyeOff } from "lucide-react";
import type { TextMode } from "../../stores/usePerformanceStore";

const OPTIONS: { mode: TextMode; label: string; icon: typeof Eye; hint: string }[] = [
  { mode: "live", label: "En directo", icon: Eye, hint: "El texto aparece mientras se habla. Es lo que más trabajo da al equipo." },
  { mode: "phrases", label: "Frases", icon: Captions, hint: "Cada frase aparece entera al terminar. Casi tan ligero como no mostrar nada." },
  { mode: "off", label: "Oculto", icon: EyeOff, hint: "No se muestra el texto (se transcribe y se guarda igual)." },
];

/**
 * Three-way switch for how the transcript is shown. `dark` is for the floating window;
 * `iconsOnly` keeps it small there.
 */
export function TextModeSwitch({
  value,
  onChange,
  iconsOnly = false,
  dark = false,
}: {
  value: TextMode;
  onChange: (mode: TextMode) => void;
  iconsOnly?: boolean;
  dark?: boolean;
}) {
  return (
    <div
      role="radiogroup"
      aria-label="Cómo se muestra la transcripción"
      className={`inline-flex items-center rounded-md p-0.5 ${dark ? "bg-white/5" : "bg-zinc-100 dark:bg-zinc-800"}`}
    >
      {OPTIONS.map(({ mode, label, icon: Icon, hint }) => {
        const on = value === mode;
        return (
          <button
            key={mode}
            type="button"
            role="radio"
            aria-checked={on}
            onClick={() => onChange(mode)}
            title={`${label}: ${hint}`}
            aria-label={label}
            className={`inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded px-1.5 text-[11px] font-medium transition-colors ${iconsOnly ? "h-6" : "h-6"} ${
              on
                ? dark
                  ? "bg-white/15 text-white"
                  : "bg-white text-zinc-900 shadow-sm dark:bg-zinc-700 dark:text-zinc-50"
                : dark
                  ? "text-zinc-400 hover:text-white"
                  : "text-zinc-500 hover:text-zinc-800 dark:text-zinc-400 dark:hover:text-zinc-100"
            }`}
          >
            <Icon className="h-3.5 w-3.5" />
            {!iconsOnly && label}
          </button>
        );
      })}
    </div>
  );
}

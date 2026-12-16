import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import { AlertTriangle, CheckCircle2, Info, X } from "lucide-react";

type BannerTone = "error" | "success" | "info" | "warning";

const BANNER_TONE: Record<BannerTone, { cls: string; Icon: typeof Info }> = {
  error: {
    cls: "border-red-200 bg-red-50 text-red-900 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-100",
    Icon: AlertTriangle,
  },
  warning: {
    cls: "border-amber-200 bg-amber-50 text-amber-900 dark:border-amber-900/60 dark:bg-amber-950/40 dark:text-amber-100",
    Icon: AlertTriangle,
  },
  success: {
    cls: "border-emerald-200 bg-emerald-50 text-emerald-900 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-100",
    Icon: CheckCircle2,
  },
  info: {
    cls: "border-accent-200 bg-accent-50 text-accent-900 dark:border-accent-900 dark:bg-accent-950/50 dark:text-accent-100",
    Icon: Info,
  },
};

export function Banner({
  tone,
  children,
  onClose,
  action,
  className = "",
}: {
  tone: BannerTone;
  children: ReactNode;
  onClose?: () => void;
  action?: ReactNode;
  className?: string;
}) {
  const { cls, Icon } = BANNER_TONE[tone];
  return (
    <div
      role={tone === "error" ? "alert" : "status"}
      className={`flex items-start gap-2 rounded-md border px-3 py-2 text-[13px] ${cls} ${className}`}
    >
      <Icon className="mt-0.5 h-4 w-4 shrink-0 opacity-80" />
      <div className="min-w-0 flex-1 break-words">{children}</div>
      {action}
      {onClose && (
        <button
          type="button"
          onClick={onClose}
          title="Cerrar"
          className="-mr-1 rounded p-0.5 opacity-60 hover:opacity-100"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      )}
    </div>
  );
}

/** Auto-dismissing success notice + sticky error, the common pattern of every store. */
export function StoreMessages({
  notice,
  error,
  onClear,
  className = "",
}: {
  notice: string | null;
  error: string | null;
  onClear: () => void;
  className?: string;
}) {
  useEffect(() => {
    if (!notice || error) return;
    const t = setTimeout(onClear, 4000);
    return () => clearTimeout(t);
  }, [notice, error, onClear]);

  if (!notice && !error) return null;
  return (
    <Banner tone={error ? "error" : "success"} onClose={onClear} className={className}>
      {error || notice}
    </Banner>
  );
}

export function EmptyState({
  icon: Icon,
  title,
  children,
  action,
  className = "",
}: {
  icon: typeof Info;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={`flex flex-col items-center justify-center px-6 py-10 text-center ${className}`}
    >
      <Icon className="mb-3 h-7 w-7 text-zinc-300 dark:text-zinc-700" />
      <p className="text-[13px] font-semibold text-zinc-700 dark:text-zinc-200">{title}</p>
      {children && (
        <div className="mt-1 max-w-sm text-xs leading-relaxed text-zinc-500 dark:text-zinc-400">
          {children}
        </div>
      )}
      {action && <div className="mt-4">{action}</div>}
    </div>
  );
}

export function Field({
  label,
  hint,
  children,
  className = "",
  group = false,
}: {
  label: string;
  hint?: ReactNode;
  children: ReactNode;
  className?: string;
  /**
   * The content is a custom picker with its own buttons and inputs: a <label> around
   * it would send every click to its first control, so a plain group is used.
   */
  group?: boolean;
}) {
  const Tag = group ? "div" : "label";
  return (
    <Tag className={`block ${className}`} {...(group ? { role: "group", "aria-label": label } : {})}>
      <span className="field-label">{label}</span>
      {children}
      {hint && (
        <span className="mt-1 block text-[11px] leading-snug text-zinc-500 dark:text-zinc-400">
          {hint}
        </span>
      )}
    </Tag>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
  className = "",
}: {
  value: T;
  options: { value: T; label: string; icon?: typeof Info; title?: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
  className?: string;
}) {
  return (
    <div className={`segmented ${className}`} role="group">
      {options.map((opt) => {
        const Icon = opt.icon;
        return (
          <button
            key={opt.value}
            type="button"
            title={opt.title}
            disabled={disabled}
            aria-pressed={value === opt.value}
            onClick={() => onChange(opt.value)}
            className="disabled:opacity-50"
          >
            {Icon && <Icon className="h-3.5 w-3.5" />}
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}

/** Page-level tab strip, rendered under a view title. */
export function TabBar<T extends string>({
  value,
  tabs,
  onChange,
}: {
  value: T;
  tabs: { value: T; label: string; icon?: typeof Info; badge?: string | number }[];
  onChange: (v: T) => void;
}) {
  return (
    <div className="flex items-end gap-1" role="tablist">
      {tabs.map((tab) => {
        const Icon = tab.icon;
        const active = tab.value === value;
        return (
          <button
            key={tab.value}
            type="button"
            role="tab"
            aria-selected={active}
            onClick={() => onChange(tab.value)}
            className={`relative inline-flex h-9 items-center gap-1.5 px-3 text-[13px] font-medium transition-colors ${
              active
                ? "text-zinc-900 dark:text-zinc-50"
                : "text-zinc-500 hover:text-zinc-800 dark:text-zinc-400 dark:hover:text-zinc-200"
            }`}
          >
            {Icon && <Icon className="h-3.5 w-3.5" />}
            {tab.label}
            {tab.badge !== undefined && (
              <span className="rounded bg-zinc-200 px-1 text-[10px] font-semibold text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
                {tab.badge}
              </span>
            )}
            {active && (
              <span className="absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-accent-600 dark:bg-accent-400" />
            )}
          </button>
        );
      })}
    </div>
  );
}

/** Standard view header: title + optional description on the left, actions on the right. */
export function ViewHeader({
  title,
  description,
  actions,
  tabs,
}: {
  title: string;
  description?: ReactNode;
  actions?: ReactNode;
  tabs?: ReactNode;
}) {
  return (
    <header className="shrink-0 border-b border-zinc-200 bg-white px-5 dark:border-zinc-800 dark:bg-zinc-900">
      <div className="flex min-h-12 flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2">
        <div className="min-w-0">
          <h1 className="text-base font-semibold tracking-tight">{title}</h1>
          {description && (
            <p className="truncate text-xs text-zinc-500 dark:text-zinc-400">{description}</p>
          )}
        </div>
        {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      {tabs && <div className="-mb-px">{tabs}</div>}
    </header>
  );
}

/**
 * Keeps a scroll container pinned to the bottom while new content arrives,
 * unless the user scrolled up to read. Returns whether we are following and a
 * function to jump back to the live edge.
 */
export function useStickToBottom<T extends HTMLElement>(
  dep: unknown
): {
  ref: RefObject<T | null>;
  following: boolean;
  jumpToBottom: () => void;
} {
  const ref = useRef<T | null>(null);
  const [following, setFollowing] = useState(true);
  const followingRef = useRef(true);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onScroll = () => {
      const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
      const next = distance < 48;
      if (next !== followingRef.current) {
        followingRef.current = next;
        setFollowing(next);
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  useLayoutEffect(() => {
    const el = ref.current;
    if (el && followingRef.current) {
      el.scrollTop = el.scrollHeight;
    }
  }, [dep]);

  const jumpToBottom = () => {
    const el = ref.current;
    if (!el) return;
    followingRef.current = true;
    setFollowing(true);
    el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  };

  return { ref, following, jumpToBottom };
}

export function Spinner({ className = "h-3.5 w-3.5" }: { className?: string }) {
  return (
    <svg className={`animate-spin ${className}`} viewBox="0 0 24 24" fill="none" aria-hidden>
      <circle cx="12" cy="12" r="9" stroke="currentColor" strokeOpacity="0.25" strokeWidth="3" />
      <path d="M21 12a9 9 0 0 0-9-9" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
    </svg>
  );
}

/**
 * A real modal: announced as a dialog, closes with Escape (unless `busy`), takes the
 * focus when it opens, keeps Tab inside it, and gives the focus back when it closes.
 */
export function Modal({
  label,
  busy = false,
  onClose,
  children,
  className = "max-w-3xl",
}: {
  label: string;
  busy?: boolean;
  onClose: () => void;
  children: ReactNode;
  className?: string;
}) {
  const panelRef = useRef<HTMLDivElement | null>(null);
  // Kept in refs so the key handler (registered once) always sees the latest values.
  const busyRef = useRef(busy);
  const closeRef = useRef(onClose);
  busyRef.current = busy;
  closeRef.current = onClose;

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const panel = panelRef.current;
    const focusables = () =>
      panel
        ? Array.from(
            panel.querySelectorAll<HTMLElement>(
              'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
            )
          )
        : [];
    (focusables()[0] ?? panel)?.focus();

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busyRef.current) {
        e.stopPropagation();
        closeRef.current();
        return;
      }
      if (e.key !== "Tab") return;
      const items = focusables();
      if (items.length === 0) {
        e.preventDefault();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (e.shiftKey && (active === first || !panel?.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !panel?.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      previous?.focus?.();
    };
  }, []);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => e.target === e.currentTarget && !busy && onClose()}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        tabIndex={-1}
        className={`flex max-h-[85vh] w-full flex-col overflow-hidden rounded-lg border border-zinc-200 bg-white shadow-xl outline-none dark:border-zinc-700 dark:bg-zinc-900 ${className}`}
      >
        {children}
      </div>
    </div>
  );
}

import { useEffect, useMemo, useState } from "react";
import { ArrowLeft, Bot, Check, GitCompare, Users } from "lucide-react";
import {
  applyTranscriptMerge,
  cancelJob,
  compareSessionTranscript,
  formatTauriError,
  listAiProfiles,
  reviewTranscriptDifferences,
  type AiReview,
  type MergeDecision,
  type SessionTranscriptRecord,
  type TranscriptComparison,
  type TranscriptDifference,
} from "../../lib/tauri";
import { formatShortClock } from "../../lib/format";
import type { AiProfileRecord } from "../../types";
import { newJobId, useJobsStore } from "../../stores/useJobsStore";
import { Banner, Segmented, Spinner } from "../ui/primitives";
import { JobProgressBar } from "../ui/JobProgressBar";

type Choice = MergeDecision["choice"];
type Filter = "relevant" | "pending" | "all";

/**
 * Word-by-word review of the main transcript against a supporting one.
 *
 * Nothing changes until «Aplicar»: each difference is decided by the user (keep the
 * main text, take the other, or write it), optionally with a suggestion from the
 * AI that the user can accept or overrule. Applying keeps a copy of the transcript
 * as it was, so a merge can always be undone.
 */
export function MergeReview({
  transcript,
  onClose,
}: {
  transcript: SessionTranscriptRecord;
  /** With a message when something was applied. */
  onClose: (applied: string | null) => void;
}) {
  const [cmp, setCmp] = useState<TranscriptComparison | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [decisions, setDecisions] = useState<Record<number, { choice: Choice; text?: string }>>({});
  const [editing, setEditing] = useState<number | null>(null);
  const [filter, setFilter] = useState<Filter>("relevant");
  const [useSpeakers, setUseSpeakers] = useState(false);
  const [review, setReview] = useState<AiReview | null>(null);
  const [reviewJob, setReviewJob] = useState<string | null>(null);
  const job = useJobsStore((s) => (reviewJob ? s.jobs[reviewJob] : undefined));
  const [profiles, setProfiles] = useState<AiProfileRecord[]>([]);
  const [profileId, setProfileId] = useState<string>("");
  const [applying, setApplying] = useState(false);

  useEffect(() => {
    compareSessionTranscript(transcript.id)
      .then((c) => {
        setCmp(c);
        // Names from the other transcript are offered, not imposed.
        setUseSpeakers(false);
      })
      .catch((e) => setError(formatTauriError(e)));
    listAiProfiles()
      .then((p) => {
        setProfiles(p);
        setProfileId((p.find((x) => x.isDefault) ?? p[0])?.id ?? "");
      })
      .catch(() => {});
  }, [transcript.id]);

  const verdictById = useMemo(() => new Map((review?.verdicts ?? []).map((v) => [v.id, v])), [review]);

  const shown = useMemo(() => {
    if (!cmp) return [];
    return cmp.differences.filter((d) =>
      filter === "all" ? true : filter === "pending" ? !decisions[d.id] && !d.minor : !d.minor
    );
  }, [cmp, filter, decisions]);

  const decide = (id: number, choice: Choice, text?: string) =>
    setDecisions((prev) => ({ ...prev, [id]: { choice, text } }));

  const runReview = async () => {
    if (!cmp) return;
    const id = newJobId();
    setReviewJob(id);
    setError(null);
    try {
      const r = await reviewTranscriptDifferences(id, transcript.id, profileId || null);
      setReview(r);
      // The AI's suggestions are pre-selected only where the user has not decided.
      setDecisions((prev) => {
        const next = { ...prev };
        for (const v of r.verdicts) {
          if (!next[v.id]) next[v.id] = { choice: v.choice, text: v.text ?? undefined };
        }
        return next;
      });
    } catch (e) {
      if (useJobsStore.getState().jobs[id]?.phase !== "cancelled") setError(formatTauriError(e));
    } finally {
      useJobsStore.getState().forget(id);
      setReviewJob(null);
    }
  };

  const changes = Object.entries(decisions).filter(([, d]) => d.choice !== "primary");
  const apply = async () => {
    if (!cmp) return;
    setApplying(true);
    setError(null);
    try {
      const list: MergeDecision[] = Object.entries(decisions).map(([id, d]) => ({ id: Number(id), choice: d.choice, text: d.text ?? null }));
      const r = await applyTranscriptMerge(transcript.id, cmp.fingerprint, list, useSpeakers);
      onClose(
        r.textsChanged + r.speakersChanged === 0
          ? "No había nada que cambiar."
          : `Fusión aplicada: ${r.textsChanged} fragmentos corregidos${r.speakersChanged ? ` y ${r.speakersChanged} con su hablante` : ""}. La versión anterior queda guardada en «Transcripciones».`
      );
    } catch (e) {
      setError(formatTauriError(e));
      setApplying(false);
    }
  };

  if (!cmp) {
    return (
      <div className="mx-auto max-w-3xl px-4 py-3">
        <button type="button" className="btn btn-ghost btn-sm" onClick={() => onClose(null)}>
          <ArrowLeft className="h-3.5 w-3.5" /> Volver
        </button>
        {error ? <Banner tone="error">{error}</Banner> : <p className="flex items-center gap-2 py-6 text-xs text-zinc-500"><Spinner /> Comparando palabra por palabra…</p>}
      </div>
    );
  }

  const sim = Math.round(cmp.similarity * 100);
  const blocks = cmp.differences.filter((d) => d.block).length;
  const reviewing = reviewJob !== null;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="shrink-0 space-y-2 border-b border-zinc-200 bg-white px-4 py-3 dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex items-center gap-2">
          <button type="button" className="icon-btn" onClick={() => onClose(null)} title="Volver sin aplicar" disabled={applying}>
            <ArrowLeft className="h-4 w-4" />
          </button>
          <GitCompare className="h-4 w-4 text-accent-600" />
          <p className="min-w-0 flex-1 truncate text-[13px] font-semibold" title={`Transcripción principal frente a «${transcript.title}»`}>
            Comparar con «{transcript.title}»
          </p>
          <button type="button" className="btn btn-primary btn-sm" disabled={applying || (changes.length === 0 && !useSpeakers)} onClick={() => void apply()}>
            {applying ? <Spinner /> : <Check className="h-3.5 w-3.5" />}
            Aplicar {changes.length > 0 ? `${changes.length} cambios` : ""}
          </button>
        </div>
        <p className="text-xs text-zinc-600 dark:text-zinc-300">
          Coinciden en el <strong>{sim} %</strong> de las palabras · {cmp.relevant} diferencias relevantes
          {cmp.differences.length > cmp.relevant && ` y ${cmp.differences.length - cmp.relevant} menores (muletillas, tildes)`}
          {blocks > 0 && ` · ${blocks} tramos que solo tiene una de las dos`}.
          {sim < 40 && " Son muy distintas: comprueba que sean de la misma reunión."}
        </p>

        {cmp.supportHasSpeakers && cmp.fragmentsWithSpeaker > 0 && (
          <label className="flex items-start gap-2 rounded-md bg-zinc-50 px-2.5 py-2 text-xs dark:bg-zinc-950/40">
            <input type="checkbox" className="checkbox mt-0.5" checked={useSpeakers} onChange={(e) => setUseSpeakers(e.target.checked)} />
            <span>
              <span className="inline-flex items-center gap-1 font-medium"><Users className="h-3.5 w-3.5" /> Poner los nombres de los hablantes de esta transcripción</span>
              <span className="block text-[11px] text-zinc-500">
                {cmp.fragmentsWithSpeaker} fragmentos coinciden con alguien concreto:{" "}
                {cmp.speakers.slice(0, 6).map((s) => `${s.from || "sin nombre"} → ${s.to} (${s.fragments})`).join(", ")}
              </span>
            </span>
          </label>
        )}

        <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">
          <Segmented
            value={filter}
            onChange={setFilter}
            options={[
              { value: "relevant", label: `Relevantes (${cmp.relevant})` },
              { value: "pending", label: "Sin decidir" },
              { value: "all", label: `Todas (${cmp.differences.length})` },
            ]}
          />
          <div className="ml-auto flex flex-wrap items-center gap-1.5">
            {profiles.length > 0 && (
              <select className="input h-7 w-40 text-xs" value={profileId} onChange={(e) => setProfileId(e.target.value)} disabled={reviewing} aria-label="Modelo de IA">
                {profiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            )}
            {reviewing ? (
              <button type="button" className="btn btn-sm" onClick={() => reviewJob && void cancelJob(reviewJob)}>
                Cancelar revisión
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                disabled={profiles.length === 0 || cmp.relevant === 0}
                onClick={() => void runReview()}
                title={profiles.length === 0 ? "Configura un modelo de IA en Asistente IA" : "La IA propone qué versión es correcta en cada diferencia; tú decides"}
              >
                <Bot className="h-3.5 w-3.5" /> Revisar con IA
              </button>
            )}
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setDecisions(Object.fromEntries(shown.map((d) => [d.id, { choice: "support" as Choice }])))} title="Tomar la otra versión en todas las que se ven">
              Todas de la otra
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setDecisions({})}>
              Limpiar
            </button>
          </div>
        </div>
        {reviewing && <JobProgressBar job={job} compact />}
        {review && (
          <Banner tone="info" onClose={() => setReview(null)}>
            {review.summary} Revisa las propuestas (marcadas con <Bot className="inline h-3 w-3" />) antes de aplicar.
          </Banner>
        )}
        {error && <Banner tone="error" onClose={() => setError(null)}>{error}</Banner>}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3">
        {shown.length === 0 ? (
          <p className="py-8 text-center text-xs text-zinc-500">
            {cmp.differences.length === 0 ? "Las dos transcripciones dicen lo mismo." : "No hay diferencias en esta vista."}
          </p>
        ) : (
          <ul className="mx-auto max-w-3xl space-y-2">
            {shown.map((d) => (
              <DifferenceRow
                key={d.id}
                d={d}
                decision={decisions[d.id]}
                verdict={verdictById.get(d.id)}
                editing={editing === d.id}
                onEdit={(v) => setEditing(v ? d.id : null)}
                onDecide={(c, text) => decide(d.id, c, text)}
              />
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

function DifferenceRow({
  d,
  decision,
  verdict,
  editing,
  onEdit,
  onDecide,
}: {
  d: TranscriptDifference;
  decision?: { choice: Choice; text?: string };
  verdict?: { choice: Choice; text?: string | null; reason: string };
  editing: boolean;
  onEdit: (v: boolean) => void;
  onDecide: (c: Choice, text?: string) => void;
}) {
  const [draft, setDraft] = useState(decision?.text ?? d.supportText);
  const choice = decision?.choice;
  const opt = (c: Choice, label: string, text: string, tone: string) => (
    <button
      type="button"
      onClick={() => onDecide(c)}
      aria-pressed={choice === c}
      className={`min-w-0 flex-1 rounded-md border px-2 py-1.5 text-left text-xs transition-colors ${
        choice === c ? `${tone} ring-1` : "border-zinc-200 hover:bg-zinc-50 dark:border-zinc-700 dark:hover:bg-zinc-800"
      }`}
    >
      <span className="block text-[10px] font-semibold uppercase tracking-wide text-zinc-500">
        {label}
        {verdict?.choice === c && <Bot className="ml-1 inline h-3 w-3 text-accent-600" />}
      </span>
      <span className={text ? "" : "italic text-zinc-400"}>{text || "(nada)"}</span>
    </button>
  );
  return (
    <li className={`rounded-md border p-2.5 ${d.minor ? "border-zinc-100 dark:border-zinc-800/60" : "border-zinc-200 dark:border-zinc-800"}`}>
      <p className="mb-1.5 text-[11px] text-zinc-500">
        {d.startMs != null && <span className="timestamp mr-1.5">{formatShortClock(d.startMs)}</span>}
        {d.primarySpeaker && <span className="mr-1 font-medium">{d.primarySpeaker}</span>}
        <span className="text-zinc-400">…{d.contextBefore}</span> <span className="rounded bg-amber-100 px-1 dark:bg-amber-900/40">·</span>{" "}
        <span className="text-zinc-400">{d.contextAfter}…</span>
        {d.minor && <span className="ml-1.5 rounded bg-zinc-100 px-1 text-[10px] dark:bg-zinc-800">menor</span>}
        {d.block && <span className="ml-1.5 rounded bg-zinc-100 px-1 text-[10px] dark:bg-zinc-800">tramo largo</span>}
      </p>
      <div className="flex gap-2">
        {opt("primary", "Principal", d.primaryText, "border-accent-400 bg-accent-50 ring-accent-400 dark:bg-accent-500/10")}
        {opt("support", d.supportSpeaker ? `Apoyo · ${d.supportSpeaker}` : "Apoyo", d.supportText, "border-peer-400 bg-peer-50 ring-peer-400 dark:bg-peer-500/10")}
      </div>
      {editing ? (
        <div className="mt-1.5 flex gap-1.5">
          <input autoFocus className="input h-7 flex-1 text-xs" value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => {
            if (e.key === "Enter") {
              onDecide("custom", draft);
              onEdit(false);
            }
            if (e.key === "Escape") onEdit(false);
          }} />
          <button type="button" className="btn btn-sm" onClick={() => {
            onDecide("custom", draft);
            onEdit(false);
          }}>
            Usar
          </button>
        </div>
      ) : (
        <div className="mt-1.5 flex items-center gap-2 text-[11px]">
          <button type="button" className="text-accent-700 hover:underline dark:text-accent-300" onClick={() => {
            setDraft(decision?.choice === "custom" ? decision.text ?? "" : verdict?.text ?? d.supportText);
            onEdit(true);
          }}>
            Escribirlo yo
          </button>
          {choice === "custom" && <span className="text-zinc-600 dark:text-zinc-300">→ «{decision?.text}»</span>}
          {verdict && <span className="ml-auto truncate text-zinc-500" title={verdict.reason}><Bot className="mr-0.5 inline h-3 w-3" />{verdict.reason}</span>}
        </div>
      )}
    </li>
  );
}

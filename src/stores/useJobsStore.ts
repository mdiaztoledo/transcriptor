import { create } from "zustand";
import type { JobProgress } from "../lib/tauri";

interface JobsState {
  /** Latest progress of every import or retranscription seen, by job id. */
  jobs: Record<string, JobProgress>;
  apply: (p: JobProgress) => void;
  forget: (jobId: string) => void;
}

export const useJobsStore = create<JobsState>()((set) => ({
  jobs: {},
  apply: (p) =>
    set((s) => {
      const prev = s.jobs[p.jobId];
      // Progress never goes backwards, even if events arrive out of order.
      if (prev && prev.phase !== "done" && p.phase !== "failed" && p.phase !== "cancelled" && p.fraction < prev.fraction && p.phase === prev.phase) {
        return s;
      }
      return { jobs: { ...s.jobs, [p.jobId]: p } };
    }),
  forget: (jobId) =>
    set((s) => {
      if (!(jobId in s.jobs)) return s;
      const next = { ...s.jobs };
      delete next[jobId];
      return { jobs: next };
    }),
}));

export function newJobId(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `job-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

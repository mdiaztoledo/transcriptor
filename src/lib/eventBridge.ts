import { useEffect } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  onAiStreamDelta,
  onAiStreamDone,
  onAiStreamError,
  onAppShortcut,
  onAudioDeviceEvent,
  onAudioLevels,
  onJobProgress,
  onModelDownloadProgress,
  onRagReindexProgress,
  onTranscriptFinal,
  onTranscriptPartial,
} from "./tauri";
import { useAiStore } from "../stores/useAiStore";
import { useAudioStore } from "../stores/useAudioStore";
import { useJobsStore } from "../stores/useJobsStore";
import { useLiveTranscriptStore } from "../stores/useLiveTranscriptStore";
import { useModelsStore } from "../stores/useModelsStore";
import { useRagStore } from "../stores/useRagStore";

/**
 * Subscribes to several Tauri events and returns a synchronous cleanup.
 * `listen()` resolves asynchronously, so a cleanup that runs first (React
 * StrictMode, fast unmount) must still detach the listener once it resolves —
 * otherwise handlers leak and events are processed twice.
 */
export function subscribeAll(subscriptions: Promise<UnlistenFn>[]): () => void {
  let disposed = false;
  const unlisteners: UnlistenFn[] = [];
  for (const sub of subscriptions) {
    void sub
      .then((fn) => {
        if (disposed) fn();
        else unlisteners.push(fn);
      })
      .catch(() => {});
  }
  return () => {
    disposed = true;
    for (const fn of unlisteners.splice(0)) fn();
  };
}

/**
 * App-wide bridge between native events and the stores. Mounted once in the
 * shell so events keep flowing while the user navigates between views.
 */
export function useNativeEventBridge() {
  useEffect(() => {
    const live = useLiveTranscriptStore.getState();
    const audio = useAudioStore.getState();
    const models = useModelsStore.getState();
    const ai = useAiStore.getState();
    const rag = useRagStore.getState();

    void live.syncLiveState();

    return subscribeAll([
      onTranscriptPartial(live.applyPartial),
      onTranscriptFinal(live.applyFinal),
      onAudioLevels(audio.setLevels),
      onJobProgress(useJobsStore.getState().apply),
      onAudioDeviceEvent(audio.setLastDeviceEvent),
      onModelDownloadProgress(models.applyProgress),
      onRagReindexProgress(rag.setReindexProgress),
      onAiStreamDelta((ev) => {
        ai.handleStreamDelta(ev);
        rag.handleStreamDelta(ev);
      }),
      onAiStreamDone((ev) => {
        void ai.handleStreamDone(ev);
        void rag.handleStreamDone(ev);
      }),
      onAiStreamError((ev) => {
        ai.handleStreamError(ev);
        rag.handleStreamError(ev);
      }),
      onAppShortcut((ev) => {
        const store = useLiveTranscriptStore.getState();
        if (ev.action === "toggleRecording") {
          if (store.status.active) void store.stopLive();
          else void store.startLive(useAudioStore.getState().config);
        } else {
          void store.syncLiveState();
        }
      }),
    ]);
  }, []);
}

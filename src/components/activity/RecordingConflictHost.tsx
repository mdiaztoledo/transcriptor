import { useActivityStore } from "../../stores/useActivityStore";
import { useRecordingConflict } from "../../stores/useRecordingConflict";
import { markRecordingDecided, setQueueAudioAfterRecording, useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { RecordingConflictDialog, type RecordChoice } from "./RecordingConflictDialog";

/**
 * The one place the «record while activity runs» question is answered. It is fed by the
 * store, so it comes up whether the recording was started from the screen, the keyboard
 * shortcut or the tray.
 */
export function RecordingConflictHost() {
  const pending = useRecordingConflict((s) => s.pending);
  const clear = useRecordingConflict((s) => s.clear);
  const open = useActivityStore((s) => s.open);
  if (!pending) return null;

  const choose = async (choice: RecordChoice) => {
    clear();
    const live = useLiveTranscriptStore.getState();
    const act = useActivityStore.getState();
    const start = () => {
      markRecordingDecided();
      void live.startLive(pending.capture);
    };
    if (choice === "start-anyway") {
      start();
    } else if (choice === "pause-and-record") {
      // The queue pauses for the recording and resumes when it stops. If the pause fails,
      // the recording does not start: it would share the machine with the queue.
      try {
        await act.pause(true);
      } catch (err) {
        useLiveTranscriptStore.setState({ error: err instanceof Error ? err.message : String(err) });
        return;
      }
      act.setResumeAfterRecording(true);
      start();
    } else if (choice === "audio-only") {
      // Only the audio is saved: nothing transcribed, no model loaded.
      live.setRecordOnly(true);
      start();
    } else if (choice === "audio-queue") {
      // Audio only now; its transcription joins the queue when the recording ends.
      live.setRecordOnly(true);
      setQueueAudioAfterRecording(true);
      start();
    }
  };

  return (
    <RecordingConflictDialog
      queued={open.length}
      running={open.some((t) => t.status === "running")}
      onChoose={choose}
      onCancel={clear}
    />
  );
}

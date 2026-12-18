import { useEffect, useState } from "react";
import { AppShell } from "./components/layout/AppShell";
import { AiWorkspaceView } from "./components/ai/AiWorkspaceView";
import { LibraryView } from "./components/library/LibraryView";
import { ModelManagerView } from "./components/models/ModelManagerView";
import { ActivityView } from "./components/activity/ActivityView";
import { LeftoverQueueDialog } from "./components/activity/LeftoverQueueDialog";
import { RecordingConflictHost } from "./components/activity/RecordingConflictHost";
import { useActivityStore } from "./stores/useActivityStore";
import { startAutomaticUpdateCheck } from "./stores/useUpdateStore";

import { RecorderView } from "./components/recorder/RecorderView";
import { OverlaySubtitlesView } from "./components/recorder/OverlaySubtitlesView";
import { SettingsView } from "./components/settings/SettingsView";
import { SetupWizard } from "./components/setup/SetupWizard";
import { isSetupCompleted } from "./lib/tauri";
import { useAppStore } from "./stores/useAppStore";

const isOverlayMode =
  new URLSearchParams(window.location.search).get("mode") === "overlay";

export function App() {
  // Once per start: a queue left from the last run is offered, not started.
  const [leftover, setLeftover] = useState(false);
  useEffect(() => {
    void useActivityStore.getState().refresh().then(() => {
      if (useActivityStore.getState().open.length > 0) setLeftover(true);
    });
  }, []);
  // Looks for a newer version once per start, silently (not from the floating window).
  useEffect(() => {
    if (!isOverlayMode) startAutomaticUpdateCheck();
  }, []);
  const activeSection = useAppStore((s) => s.activeSection);
  const loadSystemStatus = useAppStore((s) => s.loadSystemStatus);
  const setupOpen = useAppStore((s) => s.setupOpen);
  const setSetupOpen = useAppStore((s) => s.setSetupOpen);

  useEffect(() => {
    if (isOverlayMode) return;
    void loadSystemStatus();
    // First run: offer the setup wizard once (it can be reopened from Settings).
    void isSetupCompleted()
      .then((done) => !done && setSetupOpen(true))
      .catch(() => {});
  }, [loadSystemStatus, setSetupOpen]);

  if (isOverlayMode) {
    return <OverlaySubtitlesView />;
  }

  let content;
  switch (activeSection) {
    case "library":
      content = <LibraryView />;
      break;
    case "ai":
      content = <AiWorkspaceView />;
      break;
    case "models":
      content = <ModelManagerView />;
      break;
    case "activity":
      content = <ActivityView />;
      break;
    case "settings":
      content = <SettingsView />;
      break;
    default:
      content = <RecorderView />;
  }

  return (
    <AppShell>
      {content}
      {setupOpen && <SetupWizard onClose={() => setSetupOpen(false)} />}
      {leftover && <LeftoverQueueDialog onDone={() => setLeftover(false)} />}
      <RecordingConflictHost />
    </AppShell>
  );
}

export default App;

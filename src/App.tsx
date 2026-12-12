import { useEffect } from "react";
import { AppShell } from "./components/layout/AppShell";
import { AiWorkspaceView } from "./components/ai/AiWorkspaceView";
import { LibraryView } from "./components/library/LibraryView";
import { ModelManagerView } from "./components/models/ModelManagerView";
import { RecorderView } from "./components/recorder/RecorderView";
import { OverlaySubtitlesView } from "./components/recorder/OverlaySubtitlesView";
import { SettingsView } from "./components/settings/SettingsView";
import { useAppStore } from "./stores/useAppStore";

const isOverlayMode =
  new URLSearchParams(window.location.search).get("mode") === "overlay";

export function App() {
  const activeSection = useAppStore((s) => s.activeSection);
  const loadSystemStatus = useAppStore((s) => s.loadSystemStatus);

  useEffect(() => {
    if (!isOverlayMode) void loadSystemStatus();
  }, [loadSystemStatus]);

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
    case "settings":
      content = <SettingsView />;
      break;
    default:
      content = <RecorderView />;
  }

  return <AppShell>{content}</AppShell>;
}

export default App;

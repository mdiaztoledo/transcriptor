import { useEffect } from "react";
import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { StoreMessages } from "../ui/primitives";
import { LibraryCollections } from "./LibraryCollections";
import { SessionDetailPane } from "./SessionDetailPane";
import { SessionList } from "./SessionList";

export function LibraryView() {
  const loadAll = useLibraryStore((s) => s.loadAll);
  const notice = useLibraryStore((s) => s.notice);
  const error = useLibraryStore((s) => s.error);
  const clearMessages = useLibraryStore((s) => s.clearMessages);
  const collectionsOpen = useAppStore((s) => s.libraryCollectionsOpen);
  const toggleCollections = useAppStore((s) => s.toggleLibraryCollections);

  useEffect(() => {
    // Coming back from the assistant: show the session that was being analysed.
    const aiSession = useAiStore.getState().selectedSessionId;
    const lib = useLibraryStore.getState();
    const fromAssistant = useAppStore.getState().previousSection === "ai";
    // A jump to a precise moment (citation, search hit) already chose its session.
    if (fromAssistant && lib.pendingSeekMs === null && aiSession && aiSession !== lib.selectedSessionId) {
      void lib.selectSession(aiSession);
    }
    void loadAll();
  }, [loadAll]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex min-h-0 flex-1">
        {collectionsOpen && (
          <aside className="w-48 shrink-0 border-r border-zinc-200 bg-zinc-50/60 dark:border-zinc-800 dark:bg-zinc-900/40">
            <LibraryCollections />
          </aside>
        )}

        <aside className="flex w-72 shrink-0 flex-col border-r border-zinc-200 bg-white xl:w-80 dark:border-zinc-800 dark:bg-zinc-900">
          <div className="flex h-12 shrink-0 items-center gap-2 border-b border-zinc-200 px-3 dark:border-zinc-800">
            <button
              type="button"
              className="icon-btn"
              onClick={toggleCollections}
              title={collectionsOpen ? "Ocultar carpetas y etiquetas" : "Mostrar carpetas y etiquetas"}
            >
              {collectionsOpen ? <PanelLeftClose className="h-4 w-4" /> : <PanelLeftOpen className="h-4 w-4" />}
            </button>
            <h1 className="text-base font-semibold tracking-tight">Biblioteca</h1>
          </div>
          <div className="min-h-0 flex-1">
            <SessionList />
          </div>
        </aside>

        <section className="relative flex min-w-0 flex-1 flex-col bg-white dark:bg-zinc-900">
          {(notice || error) && (
            <div className="absolute top-2 right-3 left-3 z-40">
              <StoreMessages notice={notice} error={error} onClear={clearMessages} className="shadow-md" />
            </div>
          )}
          <SessionDetailPane />
        </section>
      </div>
    </div>
  );
}

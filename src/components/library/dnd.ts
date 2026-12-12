/** Drag-and-drop payload for moving sessions between folders. */
export const SESSION_DND_TYPE = "application/x-transcriptor-sessions";

export function setDraggedSessions(e: React.DragEvent, ids: string[]) {
  e.dataTransfer.setData(SESSION_DND_TYPE, JSON.stringify(ids));
  e.dataTransfer.setData("text/plain", `${ids.length} sesión(es)`);
  e.dataTransfer.effectAllowed = "move";
}

export function readDraggedSessions(e: React.DragEvent): string[] {
  try {
    const raw = e.dataTransfer.getData(SESSION_DND_TYPE);
    const parsed = raw ? (JSON.parse(raw) as unknown) : [];
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

export function isSessionDrag(e: React.DragEvent): boolean {
  return Array.from(e.dataTransfer.types).includes(SESSION_DND_TYPE);
}

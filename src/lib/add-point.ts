import type { QueueItem } from "./tauri";

/// Where + puts a track in Up next. Manual picks always play before automatic
/// picks, and an added track joins the end of the manual picks, so the tracks
/// just before it are the last manual picks and every automatic pick follows it.
export function queueAddPoint(reserved: QueueItem | null | undefined, pending: readonly QueueItem[]) {
  const items = reserved ? [reserved, ...pending] : [...pending];
  const before = items.filter((item) => item.origin === "manual");
  return { before, automaticAfter: items.length - before.length };
}

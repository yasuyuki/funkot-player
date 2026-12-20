import type { QueueItem } from "./tauri";

interface UpNextQueue {
  reserved: QueueItem | null;
  pending: QueueItem[];
  reserved_prepared?: boolean;
  reserved_swappable?: boolean;
  transition_in_secs?: number | null;
}

interface BadgeText {
  queuePreparing: string;
  queuePrepared: string;
  transitionIn: (time: string) => string;
}

/// Up next in play order: the prepared entry first, then the rest. The Up next tab and the
/// dock both list exactly this, so the two never disagree about what Up next holds.
export function upNextItems(queue: UpNextQueue | null | undefined): QueueItem[] {
  if (!queue) return [];
  return queue.reserved ? [queue.reserved, ...queue.pending] : [...queue.pending];
}

/// The state shown on the first entry while it is the prepared one.
export function reservedBadge(queue: UpNextQueue, t: BadgeText): string {
  if (!(queue.reserved_prepared ?? true)) return t.queuePreparing;
  const secs = queue.transition_in_secs ?? null;
  if (!(queue.reserved_swappable ?? false) || secs === null) return t.queuePrepared;
  const n = Math.max(0, Math.floor(secs));
  return t.transitionIn(`${Math.floor(n / 60)}:${String(n % 60).padStart(2, "0")}`);
}

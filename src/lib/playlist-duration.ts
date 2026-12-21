import type { Messages } from "./locales/en";
import type { PlaylistSummary } from "./tauri";

export function formatDuration(secs: number | null | undefined): string {
  if (secs === null || secs === undefined) return "-";
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/// `h:mm:ss`, or `m:ss` below an hour.
export function clock(secs: number): string {
  const total = Math.max(0, Math.round(secs));
  const hours = Math.floor(total / 3600), minutes = Math.floor(total / 60) % 60, seconds = total % 60;
  const tail = `${String(minutes).padStart(hours ? 2 : 1, "0")}:${String(seconds).padStart(2, "0")}`;
  return hours ? `${hours}:${tail}` : tail;
}

/// The on-air length that #186 computes for a playlist, with the unanalyzed count it leaves out.
export function playlistDuration(t: Messages, list: PlaylistSummary | null): { text: string; label: string } | null {
  if (!list?.duration || list.total === 0) return null;
  const time = clock(list.duration.secs);
  return { text: t.playlistDuration(time, list.duration.unanalyzed), label: t.playlistDurationLabel(time, list.duration.unanalyzed) };
}

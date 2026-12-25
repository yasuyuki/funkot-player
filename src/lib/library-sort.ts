import type { AnalysisProgress, TrackRow } from "./tauri";

export type LibrarySortKey = "recent" | "title" | "artist";

function comparePath(a: string, b: string): number {
  if (a < b) return -1;
  if (a > b) return 1;
  return 0;
}

const JA_COLLATOR = new Intl.Collator("ja");

function compareTitleThenPath(a: TrackRow, b: TrackRow): number {
  return (
    JA_COLLATOR.compare(a.title, b.title) || comparePath(a.path, b.path)
  );
}

export function sortLibraryRows(
  rows: readonly TrackRow[],
  sortKey: LibrarySortKey,
): TrackRow[] {
  return rows.slice().sort((a, b) => {
    if (sortKey === "recent") {
      if (a.added_order !== b.added_order) {
        if (a.added_order === null) return 1;
        if (b.added_order === null) return -1;
        return b.added_order - a.added_order;
      }
      return compareTitleThenPath(a, b);
    }
    if (sortKey === "artist") {
      const byArtist = JA_COLLATOR.compare(a.artist, b.artist);
      if (byArtist !== 0) return byArtist;
    }
    return JA_COLLATOR.compare(a.title, b.title);
  });
}

export function nextLibrarySortKey(
  current: LibrarySortKey,
): LibrarySortKey {
  if (current === "recent") return "title";
  if (current === "title") return "artist";
  return "recent";
}

export function preserveLibraryAddedOrder(
  previous: TrackRow | undefined,
  incoming: TrackRow,
): TrackRow {
  if (previous && previous.content_hash !== incoming.content_hash) return previous;
  if (incoming.added_order !== null || previous?.added_order == null) {
    return incoming;
  }
  return { ...incoming, added_order: previous.added_order };
}

/** Keep the label on screen when a row for the same content was read before it was saved. */
export function keepShownLabel(
  shown: TrackRow | undefined,
  incoming: TrackRow,
): TrackRow {
  if (
    !shown ||
    shown.content_hash !== incoming.content_hash ||
    shown.label === incoming.label
  ) {
    return incoming;
  }
  return { ...incoming, label: shown.label, is_funkot: shown.is_funkot };
}

export function applyAnalysisProgressBatch(
  library: ReadonlyMap<string, TrackRow>,
  batch: readonly AnalysisProgress[],
): {
  library: Map<string, TrackRow>;
  analysis: { done: number; total: number; name: string };
} {
  const nextLibrary = new Map(library);
  for (const progress of batch) {
    const previous = nextLibrary.get(progress.row.path);
    if (previous) {
      nextLibrary.set(
        progress.row.path,
        preserveLibraryAddedOrder(previous, keepShownLabel(previous, progress.row)),
      );
    }
  }
  const last = batch[batch.length - 1];
  return {
    library: nextLibrary,
    analysis: {
      done: last.done,
      total: last.total,
      name: last.name,
    },
  };
}

export function applyAnalysisProgress(
  library: ReadonlyMap<string, TrackRow>,
  progress: AnalysisProgress,
): {
  library: Map<string, TrackRow>;
  analysis: { done: number; total: number; name: string };
} {
  return applyAnalysisProgressBatch(library, [progress]);
}

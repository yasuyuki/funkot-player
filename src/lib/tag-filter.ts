import type { EffectiveTag, TrackRow, TrackTagState, TrackTagsSnapshot } from "./tauri";
export type TagChoice = Pick<EffectiveTag, "key" | "kind" | "value">;

/**
 * The tag part of a library search (#199, decided 2026-12-13).
 * A track has at most one production year, so the selected years always join with OR.
 * `all`: (any selected year) AND every selected tag. `any`: any selected year OR any selected tag.
 * `yearUnset` is an extra AND in both modes. Paused conditions are removed before a filter is built.
 */
export type TagFilter = {
  keys: readonly string[];
  mode: "all" | "any";
  yearUnset: boolean;
};

export type TagIndex = {
  tracks: Map<string, { keys: ReadonlySet<string>; state: TrackTagState | null }>;
  candidates: Array<TagChoice & { count: number }>;
};

const kindOrder: Record<string, number> = { year: 0, tag: 1 };

export function buildTagIndex(rows: readonly TrackRow[], snapshot: TrackTagsSnapshot | null): TagIndex {
  const tracks = new Map<string, { keys: ReadonlySet<string>; state: TrackTagState | null }>();
  const candidates = new Map<string, TagChoice & { count: number }>();
  for (const row of rows) {
    const state = snapshot?.tracks[row.path] ?? null;
    const current = state !== null && state.content_hash !== null && state.content_hash === row.content_hash;
    const keys = new Set<string>();
    if (current) {
      for (const tag of state.effective) {
        keys.add(tag.key);
      }
      for (const tag of state.effective) {
        const existing = candidates.get(tag.key);
        if (existing) {
          if (tag.value < existing.value) existing.value = tag.value;
          continue;
        }
        candidates.set(tag.key, { key: tag.key, kind: tag.kind, value: tag.value, count: 0 });
      }
      for (const key of keys) candidates.get(key)!.count += 1;
    }
    tracks.set(row.path, { keys, state: current ? state : null });
  }
  return {
    tracks,
    candidates: [...candidates.values()].sort((a, b) => {
      const order = (kindOrder[a.kind] ?? 9) - (kindOrder[b.kind] ?? 9);
      if (order) return order;
      return a.kind === "year" ? Number(a.value) - Number(b.value) : a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
    }),
  };
}

export function matchesTagFilter(index: TagIndex, path: string, filter: TagFilter): boolean {
  const entry = index.tracks.get(path);
  if (!entry) return false;
  if (filter.keys.length && !keysMatch(entry.keys, filter)) return false;
  if (!filter.yearUnset) return true;
  const state = entry.state;
  if (!state || state.effective.some((tag) => tag.kind === "year")) return false;
  return state.manual.year.mode === "unset" || state.metadata_status !== "pending";
}

function keysMatch(keys: ReadonlySet<string>, filter: TagFilter): boolean {
  let years = 0, yearHit = false, tagHit = false, tagMiss = false;
  for (const key of filter.keys) {
    const has = keys.has(key);
    if (key.startsWith("year:")) { years += 1; yearHit ||= has; }
    else if (has) tagHit = true; else tagMiss = true;
  }
  return filter.mode === "all" ? (years === 0 || yearHit) && !tagMiss : yearHit || tagHit;
}

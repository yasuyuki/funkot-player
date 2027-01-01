// The tag editor's one field: find an existing tag or create one (#199 B).
//
// Existing tags are listed first; creating a tag is the last option and is never preselected
// while an existing tag matches, so typing "コー" and pressing Enter adds "コール", not "コー".
// Identity follows Tag::key in player-core/src/tag_core/store.rs: trimmed NFC value, ASCII case folded.
// Near spellings are different tags and are listed side by side, never merged.

export const MAX_TAG_SCALARS = 128;
export const MAX_TAGS = 128;

export function cleanTag(raw: string): string { return raw.trim().normalize("NFC"); }
export function tagKey(value: string): string {
  return `tag:${cleanTag(value).replace(/[A-Z]/g, (c) => c.toLowerCase())}`;
}

export type LibraryTag = { key: string; value: string; count: number };
export type EntryState = "" | "has" | "added" | "removed";
export type TagEntryOption =
  | { kind: "existing"; key: string; value: string; count: number; state: EntryState; partial: number }
  | { kind: "new"; key: string; value: string };

/**
 * `attached` maps a tag key to how many of the edited tracks carry it; `total` is the number of
 * tracks. A tag on every track is "has" (choosing it does nothing); on some tracks, choosing it
 * adds it to the rest.
 */
export function tagEntryOptions(
  input: string,
  library: readonly LibraryTag[],
  attached: ReadonlyMap<string, number>,
  total: number,
  draft: { add: ReadonlyMap<string, string>; remove: ReadonlyMap<string, string> },
  limit = 6,
): TagEntryOption[] {
  const value = cleanTag(input);
  if (!value) return [];
  const low = value.toLowerCase();
  const key = tagKey(value);
  const known = library.filter((t) => t.value.toLowerCase().includes(low))
    .sort((a, b) => Number(b.value.toLowerCase() === low) - Number(a.value.toLowerCase() === low)
      || Number(b.value.toLowerCase().startsWith(low)) - Number(a.value.toLowerCase().startsWith(low))
      || b.count - a.count)
    .slice(0, limit);
  const out: TagEntryOption[] = known.map((t) => {
    const n = attached.get(t.key) ?? 0;
    const state: EntryState = draft.add.has(t.key) ? "added" : draft.remove.has(t.key) ? "removed" : n > 0 && n === total ? "has" : "";
    return { kind: "existing", key: t.key, value: t.value, count: t.count, state, partial: n > 0 && n < total ? n : 0 };
  });
  const exists = library.some((t) => t.key === key) || attached.has(key) || draft.add.has(key);
  if (!exists) out.push({ kind: "new", key, value });
  return out;
}

/** The option Enter takes without the user moving: the first usable existing tag; the new tag only
 * when no existing tag matches at all; otherwise none (-1). */
export function defaultTagOption(options: readonly TagEntryOption[]): number {
  const existing = options.findIndex((o) => o.kind === "existing" && o.state !== "has");
  if (existing >= 0) return existing;
  if (options.some((o) => o.kind === "existing")) return -1;
  return options.findIndex((o) => o.kind === "new");
}

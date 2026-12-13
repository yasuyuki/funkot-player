// The library search typed into one entry (#199 One Entry Liner, decided 2026-12-13).
//
// A query is an ordered list of conditions. Each condition is a production year, a tag, a text
// fragment or "year unset", and each can be paused: a paused condition keeps its value and place
// but takes no part in the result or in any count. See docs/track-tags.md "Library search".
import { matchesTagFilter, type TagChoice, type TagFilter, type TagIndex } from "./tag-filter";

export type ConditionKey = string; // "year:2015" | "tag:<key>" | "text" | "unset"
export const TEXT: ConditionKey = "text";
export const UNSET: ConditionKey = "unset";

export type SearchQuery = {
  readonly tags: readonly TagChoice[]; // years and tags, in the order they were added
  readonly text: string;
  readonly yearUnset: boolean;
  readonly mode: "all" | "any";
  readonly paused: readonly ConditionKey[];
};

export const emptyQuery: SearchQuery = { tags: [], text: "", yearUnset: false, mode: "all", paused: [] };

export type Condition =
  | { key: ConditionKey; kind: "year" | "tag"; value: string; paused: boolean }
  | { key: typeof TEXT; kind: "text"; value: string; paused: boolean }
  | { key: typeof UNSET; kind: "unset"; value: ""; paused: boolean };

/** Every condition in display order: years, tags, text, year unset. Pausing never moves one. */
export function conditions(q: SearchQuery): Condition[] {
  const paused = new Set(q.paused);
  const out: Condition[] = [];
  for (const kind of ["year", "tag"] as const)
    for (const tag of q.tags) if (tag.kind === kind) out.push({ key: tag.key, kind, value: tag.value, paused: paused.has(tag.key) });
  if (q.text) out.push({ key: TEXT, kind: "text", value: q.text, paused: paused.has(TEXT) });
  if (q.yearUnset) out.push({ key: UNSET, kind: "unset", value: "", paused: paused.has(UNSET) });
  return out;
}

/** What the result is computed from: the conditions that are not paused. */
export type ActiveSearch = TagFilter & { text: string };

export function active(q: SearchQuery): ActiveSearch {
  const paused = new Set(q.paused);
  return {
    keys: q.tags.filter((tag) => !paused.has(tag.key)).map((tag) => tag.key),
    mode: q.mode,
    yearUnset: q.yearUnset && !paused.has(UNSET),
    text: paused.has(TEXT) ? "" : q.text,
  };
}

export const hasConditions = (q: SearchQuery) => q.tags.length > 0 || !!q.text || q.yearUnset;
export const hasActive = (a: ActiveSearch) => a.keys.length > 0 || !!a.text || a.yearUnset;

// ---------------------------------------------------------------- changes (each returns a new query)
export function addTag(q: SearchQuery, tag: TagChoice): SearchQuery {
  if (q.tags.some((x) => x.key === tag.key)) return q;
  return { ...q, tags: [...q.tags, { key: tag.key, kind: tag.kind, value: tag.value }] };
}
export function setText(q: SearchQuery, text: string): SearchQuery {
  return { ...q, text, paused: q.paused.filter((k) => k !== TEXT) };
}
export function remove(q: SearchQuery, key: ConditionKey): SearchQuery {
  const paused = q.paused.filter((k) => k !== key);
  if (key === TEXT) return { ...q, text: "", paused };
  if (key === UNSET) return { ...q, yearUnset: false, paused };
  return { ...q, tags: q.tags.filter((x) => x.key !== key), paused };
}
export function togglePaused(q: SearchQuery, key: ConditionKey): SearchQuery {
  return { ...q, paused: q.paused.includes(key) ? q.paused.filter((k) => k !== key) : [...q.paused, key] };
}
export function setYearUnset(q: SearchQuery, on: boolean): SearchQuery {
  return { ...q, yearUnset: on, paused: q.paused.filter((k) => k !== UNSET) };
}

// ---------------------------------------------------------------- matching
/** The existing text contract: case-insensitive substring of title, artist or the file name. */
export function textHaystack(title: string, artist: string, fileName: string): string {
  return `${title}\n${artist}\n${fileName}`.toLowerCase();
}

export type Searchable = { path: string; hay: string };

export function matches(index: TagIndex, row: Searchable, a: ActiveSearch): boolean {
  const t = a.text.trim().toLowerCase();
  if (t && !row.hay.includes(t)) return false;
  return matchesTagFilter(index, row.path, a);
}

export function counter(index: TagIndex, rows: readonly Searchable[]) {
  return (a: ActiveSearch) => { let n = 0; for (const row of rows) if (matches(index, row, a)) n++; return n; };
}

// ---------------------------------------------------------------- the one entry's options
export type SearchOption =
  | { kind: "text"; value: string; total: number; after: number | null; inUse: "" | "active" | "paused"; empty: boolean }
  | { kind: "year" | "tag"; key: string; value: string; total: number; after: number | null; inUse: "" | "active" | "paused"; similarTo?: string };

const squash = (v: string) => v.replace(/[\sー・-]/g, "");
function editDistance(a: string, b: string): number {
  if (Math.abs(a.length - b.length) > 2) return 9;
  const d = Array.from({ length: a.length + 1 }, (_, i) => [i]);
  for (let j = 1; j <= b.length; j++) d[0][j] = j;
  for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++) d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return d[a.length][b.length];
}

/**
 * Options for what is typed. Years (for digits) and tags are separate kinds even when they read
 * the same ("2015"); near spellings that are different tags are listed with `similarTo`, never
 * merged. `total` counts the whole library, `after` the current result with the option added
 * (null when nothing is active, where it would equal `total`).
 */
export function searchOptions(input: string, q: SearchQuery, index: TagIndex, countAll: (a: ActiveSearch) => number, countShown: (a: ActiveSearch) => number): SearchOption[] {
  const typed = input.normalize("NFKC").trim();
  if (!typed) return [];
  const low = typed.toLowerCase();
  const a = active(q);
  const showAfter = hasActive(a);
  const inUse = (key: string): "" | "active" | "paused" => q.tags.some((x) => x.key === key) ? (q.paused.includes(key) ? "paused" : "active") : "";
  const after = (key: string) => (showAfter && !inUse(key) ? countShown({ ...a, keys: [...a.keys, key] }) : null);
  const years = /^\d{1,4}$/.test(typed)
    ? index.candidates.filter((c) => c.kind === "year" && c.value.startsWith(typed))
      .sort((x, y) => Number(y.value === typed) - Number(x.value === typed) || y.count - x.count).slice(0, typed.length === 4 ? 1 : 3)
    : [];
  const tags = index.candidates.filter((c) => c.kind === "tag" && c.value.toLowerCase().includes(low))
    .map((c) => ({ c, rank: c.value.toLowerCase() === low ? 0 : c.value.toLowerCase().startsWith(low) ? 1 : 2 }))
    .sort((x, y) => x.rank - y.rank || y.c.count - x.c.count).slice(0, 6);
  const strong = years.some((y) => y.value === typed) || tags.some((x) => x.rank < 2);
  const textTotal = countAll({ keys: [], mode: "all", yearUnset: false, text: typed });
  const textOption: SearchOption = {
    kind: "text", value: typed, total: textTotal, empty: textTotal === 0,
    after: showAfter && q.text !== typed ? countShown({ ...a, text: typed }) : null,
    inUse: q.text === typed ? (q.paused.includes(TEXT) ? "paused" : "active") : "",
  };
  const out: SearchOption[] = [];
  if (!strong) out.push(textOption);
  for (const y of years) out.push({ kind: "year", key: y.key, value: y.value, total: y.count, after: after(y.key), inUse: inUse(y.key) });
  const top = tags[0]?.c;
  const near = (x: TagChoice) => !!top && x.key !== top.key && editDistance(squash(top.value.toLowerCase()), squash(x.value.toLowerCase())) <= 2;
  for (const { c } of tags) out.push({ kind: "tag", key: c.key, value: c.value, total: c.count, after: after(c.key), inUse: inUse(c.key), ...(near(c) ? { similarTo: top!.value } : {}) });
  if (top && typed.length >= 3) {
    const shown = new Set(tags.map((x) => x.c.key));
    for (const c of index.candidates.filter((c) => c.kind === "tag" && !shown.has(c.key) && c.value[0]?.toLowerCase() === top.value[0]?.toLowerCase() && near(c)).slice(0, 2))
      out.push({ kind: "tag", key: c.key, value: c.value, total: c.count, after: after(c.key), inUse: inUse(c.key), similarTo: top.value });
  }
  if (strong) out.push(textOption);
  return out;
}

export const optionDisabled = (o: SearchOption) => !!o.inUse || (o.kind === "text" && o.empty);
export const firstEnabled = (options: readonly SearchOption[]) => options.findIndex((o) => !optionDisabled(o));

export function chooseOption(q: SearchQuery, o: SearchOption): SearchQuery {
  if (optionDisabled(o)) return q;
  return o.kind === "text" ? setText(q, o.value) : addTag(q, { key: o.key, kind: o.kind, value: o.value });
}

// ---------------------------------------------------------------- zero results
export type ZeroFix =
  | { kind: "pause"; key: ConditionKey; count: number }
  | { kind: "pauseYears"; count: number }
  | { kind: "any"; count: number };

/**
 * Why nothing matched, and fixes that keep the user's conditions: pausing one (reversible) or
 * switching to "any". "unsetVsYear" means yearUnset (always AND) meets a required year.
 */
export function zeroResult(q: SearchQuery, count: (a: ActiveSearch) => number): { reason: "unsetVsYear" | "none"; years: string[]; fixes: ZeroFix[] } {
  const a = active(q);
  const years = q.tags.filter((t) => t.kind === "year" && a.keys.includes(t.key));
  const tagsActive = a.keys.length - years.length;
  const fixes: ZeroFix[] = [];
  const pause = (key: ConditionKey): ZeroFix => ({ kind: "pause", key, count: count(active(togglePaused(q, key))) });
  if (a.yearUnset && years.length && (a.mode === "all" || tagsActive === 0)) {
    fixes.push(pause(UNSET));
    if (years.length === 1) fixes.push(pause(years[0].key));
    else fixes.push({ kind: "pauseYears", count: count({ ...a, keys: a.keys.filter((k) => !k.startsWith("year:")) }) });
    return { reason: "unsetVsYear", years: years.map((y) => y.value), fixes };
  }
  fixes.push(...conditions(q).filter((c) => !c.paused).map((c) => pause(c.key)).filter((f) => f.count > 0).sort((x, y) => y.count - x.count).slice(0, 2));
  if (a.mode === "all" && a.keys.length > 1) { const n = count({ ...a, mode: "any" }); if (n) fixes.push({ kind: "any", count: n }); }
  return { reason: "none", years: years.map((y) => y.value), fixes };
}

export function pauseYears(q: SearchQuery): SearchQuery {
  const years = q.tags.filter((t) => t.kind === "year").map((t) => t.key);
  return { ...q, paused: [...q.paused.filter((k) => !years.includes(k)), ...years] };
}

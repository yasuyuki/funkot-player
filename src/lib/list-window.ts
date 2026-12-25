/// Which rows of a long list to mount, and how much space stands in for the rest.
export type ListWindow = {
  /** First mounted row. */
  first: number;
  /** One past the last mounted row. */
  last: number;
  /** Height of the rows above `first`. */
  before: number;
  /** Height of the rows from `last` to the end. */
  after: number;
};

/// Mounts every row that overlaps `[start, end)`, in list coordinates.
/// `size(i)` is row i's height: measured, or an estimate until it is.
/// A range that runs past either end of the list is moved inside it, keeping its length:
/// a list scrolled out of view, or measured against a view from before its rows changed,
/// still mounts the rows nearest the view.
export function listWindow(count: number, size: (index: number) => number, start: number, end: number): ListWindow {
  let total = 0;
  for (let i = 0; i < count; i += 1) total += size(i);
  const length = Math.max(0, end - start);
  if (length >= total) {
    start = 0;
    end = total;
  } else if (start < 0) {
    start = 0;
    end = length;
  } else if (end > total) {
    start = total - length;
    end = total;
  }
  let offset = 0;
  let first = count;
  let before = 0;
  let last = count;
  let afterStart = 0;
  for (let i = 0; i < count; i += 1) {
    const height = size(i);
    if (first === count && offset + height > start) {
      first = i;
      before = offset;
    }
    if (last === count && offset >= end && first !== count) {
      last = i;
      afterStart = offset;
    }
    offset += height;
  }
  if (first === count) return { first: count, last: count, before: offset, after: 0 };
  if (last === count) afterStart = offset;
  return { first, last, before, after: offset - afterStart };
}

/// One group of a grouped list: its header, then its rows.
export type KeyedGroup = { key: string; rows: readonly { key: string }[] };

/// The part of a group that a window mounts.
export type GroupSlice = {
  /** Index of the group. */
  group: number;
  /** Position of the group's header in the whole list; its rows follow. */
  start: number;
  /** Whether the header itself is mounted. */
  header: boolean;
  /** First mounted row of the group. */
  first: number;
  /** One past the last mounted row of the group. */
  last: number;
};

export function groupHeaderKey(key: string): string {
  return `group\t${key}`;
}

/// The keys of a grouped list as one run, so that a header takes up a place like a row.
export function groupedKeys(groups: readonly KeyedGroup[]): string[] {
  return groups.flatMap((group) => [groupHeaderKey(group.key), ...group.rows.map((row) => row.key)]);
}

/// Splits a window over `groupedKeys` back into the groups it touches.
export function groupSlices(groups: readonly KeyedGroup[], shown: Pick<ListWindow, "first" | "last">): GroupSlice[] {
  const slices: GroupSlice[] = [];
  let start = 0;
  groups.forEach(({ rows }, group) => {
    const firstRow = start + 1;
    const end = firstRow + rows.length;
    if (end > shown.first && start < shown.last) {
      slices.push({
        group,
        start,
        header: start >= shown.first,
        first: Math.max(0, shown.first - firstRow),
        last: Math.min(rows.length, shown.last - firstRow),
      });
    }
    start = end;
  });
  return slices;
}

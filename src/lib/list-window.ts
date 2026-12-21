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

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
export function listWindow(count: number, size: (index: number) => number, start: number, end: number): ListWindow {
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

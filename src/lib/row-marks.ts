// Marks on a library row's second line (#201, One Entry Liner): another file with the same title
// and artist but different content, and copies with the same content.

export type RowMark = { format: string; sameName: number; sameContent: number };

type Row = { path: string; title: string; artist: string; content_hash: string | null };

export function fileFormat(path: string): string {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toUpperCase() : "";
}

/** Rows that need no mark are absent. Counts include the row itself. */
export function rowMarks(rows: readonly Row[]): Map<string, RowMark> {
  const byName = new Map<string, Row[]>();
  const byHash = new Map<string, number>();
  for (const row of rows) {
    const key = `${row.title}\u0000${row.artist}`;
    const group = byName.get(key);
    if (group) group.push(row); else byName.set(key, [row]);
    if (row.content_hash) byHash.set(row.content_hash, (byHash.get(row.content_hash) ?? 0) + 1);
  }
  const marks = new Map<string, RowMark>();
  for (const group of byName.values()) {
    for (const row of group) {
      const others = group.filter((other) => other !== row && (!row.content_hash || other.content_hash !== row.content_hash));
      const sameName = others.length > 0 ? others.length + 1 : 0;
      const sameContent = row.content_hash ? byHash.get(row.content_hash)! : 0;
      if (sameName > 0 || sameContent > 1) marks.set(row.path, { format: fileFormat(row.path), sameName, sameContent: sameContent > 1 ? sameContent : 0 });
    }
  }
  return marks;
}

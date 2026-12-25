import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./list-window.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, { loader: "ts", format: "esm" });
const { groupedKeys, groupHeaderKey, groupSlices, listWindow } = await import(`data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`);

const uniform = (height) => () => height;

test("mounts only the rows that overlap the range and keeps the total height", () => {
  const w = listWindow(1000, uniform(50), 1000, 1500);
  assert.deepEqual(w, { first: 20, last: 30, before: 1000, after: 970 * 50 });
  assert.equal(w.before + (w.last - w.first) * 50 + w.after, 1000 * 50);
});

test("a row cut by either edge is mounted", () => {
  assert.deepEqual(listWindow(100, uniform(50), 1025, 1075), { first: 20, last: 22, before: 1000, after: 78 * 50 });
});

test("a range before the list keeps its length from the first row", () => {
  assert.deepEqual(listWindow(20, uniform(50), -400, 120), { first: 0, last: 11, before: 0, after: 9 * 50 });
  assert.deepEqual(listWindow(20, uniform(50), -3000, -2000), { first: 0, last: 20, before: 0, after: 0 });
  assert.deepEqual(listWindow(100, uniform(50), -3000, -2000), { first: 0, last: 20, before: 0, after: 80 * 50 });
});

test("a range past the end keeps its length back from the last row", () => {
  assert.deepEqual(listWindow(20, uniform(50), 1100, 1400), { first: 14, last: 20, before: 700, after: 0 });
});

test("a range reaching the end mounts through the last row", () => {
  assert.deepEqual(listWindow(100, uniform(50), 4920, 5100), { first: 96, last: 100, before: 4800, after: 0 });
  assert.deepEqual(listWindow(10, uniform(50), 420, 2000), { first: 0, last: 10, before: 0, after: 0 });
});

test("an empty list mounts nothing", () => {
  assert.deepEqual(listWindow(0, uniform(50), 0, 500), { first: 0, last: 0, before: 0, after: 0 });
});

test("measured heights that differ from the estimate move the window", () => {
  const sizes = [120, 40, 40, 200, 40];
  const w = listWindow(sizes.length, (i) => sizes[i], 150, 200);
  assert.deepEqual(w, { first: 1, last: 3, before: 120, after: 240 });
});

const group = (key, count) => ({ key, rows: Array.from({ length: count }, (_, i) => ({ key: `${key}/${i}` })) });

/// What a component mounts: each touched group's header and rows, as the keys it draws.
function mounted(groups, shown) {
  return groupSlices(groups, shown).flatMap(({ group, header, first, last }) => [
    ...(header ? [groupHeaderKey(groups[group].key)] : []),
    ...groups[group].rows.slice(first, last).map((row) => row.key),
  ]);
}

test("a grouped list counts each header before its rows, and no header matches a row", () => {
  const groups = [group("", 1), group("a", 2)];
  assert.deepEqual(groupedKeys(groups), [groupHeaderKey(""), "/0", groupHeaderKey("a"), "a/0", "a/1"]);
  assert.deepEqual(groupedKeys([]), []);
  const sameName = [{ key: "a", rows: [{ key: "a" }] }];
  assert.equal(new Set(groupedKeys(sameName)).size, 2);
});

test("every window over a grouped list mounts exactly its keys, in order", () => {
  const groups = [group("a", 3), group("b", 1), group("c", 0), group("d", 4)];
  const keys = groupedKeys(groups);
  for (let first = 0; first <= keys.length; first += 1) {
    for (let last = first; last <= keys.length; last += 1) {
      assert.deepEqual(mounted(groups, { first, last }), keys.slice(first, last), `${first}..${last}`);
    }
  }
});

test("a window inside one group leaves out the header and keeps the rows' places", () => {
  const groups = [group("a", 3), group("b", 100)];
  assert.deepEqual(groupSlices(groups, { first: 20, last: 30 }), [{ group: 1, start: 4, header: false, first: 15, last: 25 }]);
});

test("a window that ends on a header mounts that header without rows", () => {
  const groups = [group("a", 3), group("b", 3)];
  assert.deepEqual(groupSlices(groups, { first: 2, last: 5 }), [
    { group: 0, start: 0, header: false, first: 1, last: 3 },
    { group: 1, start: 4, header: true, first: 0, last: 0 },
  ]);
});

test("header heights move the window over a grouped list", () => {
  const groups = [group("a", 10), group("b", 10)];
  const keys = groupedKeys(groups);
  const size = (i) => (keys[i].startsWith(groupHeaderKey("")) ? 100 : 50);
  const shown = listWindow(keys.length, size, 600, 750);
  assert.deepEqual(shown, { first: 11, last: 13, before: 600, after: 450 });
  assert.deepEqual(mounted(groups, shown), [groupHeaderKey("b"), "b/0"]);
});

test("groups that appear, grow or go away are windowed as they stand", () => {
  const view = (groups) => mounted(groups, listWindow(groupedKeys(groups).length, uniform(50), 100, 200));
  const before = [group("a", 5)];
  assert.deepEqual(view(before), ["a/1", "a/2"]);
  assert.deepEqual(view([group("new", 1), ...before]), [groupHeaderKey("a"), "a/0"]);
  assert.deepEqual(view([group("new", 2), ...before]), ["new/1", groupHeaderKey("a")]);
  assert.deepEqual(view(before), ["a/1", "a/2"]);
});

test("a grouped list that empties and fills again mounts rows from a stale view", () => {
  const view = (groups) => mounted(groups, listWindow(groupedKeys(groups).length, uniform(50), 9000, 9200));
  assert.equal(view([group("a", 100), group("b", 200)]).length, 4);
  assert.deepEqual(view([]), []);
  assert.deepEqual(view([group("a", 5)]), ["a/1", "a/2", "a/3", "a/4"]);
  assert.deepEqual(view([group("a", 1)]), [groupHeaderKey("a"), "a/0"]);
});

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./list-window.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, { loader: "ts", format: "esm" });
const { listWindow } = await import(`data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`);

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

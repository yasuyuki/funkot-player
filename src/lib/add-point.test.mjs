import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./add-point.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, { loader: "ts", format: "esm" });
const { queueAddPoint } = await import(`data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`);

const manual = (id) => ({ entry_id: id, path: `/m/${id}.mp3`, origin: "manual" });
const automatic = (id) => ({ entry_id: id, path: `/m/${id}.mp3`, origin: "automatic" });

test("an added track goes after the last manual pick, ahead of the automatic picks at the end of Up next", () => {
  const point = queueAddPoint(manual("r"), [manual("a"), manual("b"), automatic("x"), automatic("y")]);
  assert.deepEqual(point.before.map((item) => item.entry_id), ["r", "a", "b"]);
  assert.equal(point.automaticAfter, 2);
});

test("with only automatic picks queued, nothing comes before an added track", () => {
  const point = queueAddPoint(null, [automatic("x"), automatic("y")]);
  assert.deepEqual(point.before, []);
  assert.equal(point.automaticAfter, 2);
});

test("with only manual picks queued, an added track is the last of Up next", () => {
  const point = queueAddPoint(undefined, [manual("a"), manual("b")]);
  assert.deepEqual(point.before.map((item) => item.entry_id), ["a", "b"]);
  assert.equal(point.automaticAfter, 0);
});

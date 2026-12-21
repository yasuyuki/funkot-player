import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./row-marks.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, { loader: "ts", format: "esm" });
const { rowMarks } = await import(`data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`);

const row = (path, title, artist, hash) => ({ path, title, artist, content_hash: hash });

test("different files with one title and artist are marked with their format and count", () => {
  const marks = rowMarks([row("/a/x.mp3", "X", "A", "1"), row("/a/x.flac", "X", "A", "2"), row("/a/y.mp3", "Y", "A", "3")]);
  assert.deepEqual(marks.get("/a/x.mp3"), { format: "MP3", sameName: 2, sameContent: 0 });
  assert.deepEqual(marks.get("/a/x.flac"), { format: "FLAC", sameName: 2, sameContent: 0 });
  assert.equal(marks.has("/a/y.mp3"), false);
});

test("copies of the same content are counted apart from namesakes", () => {
  const marks = rowMarks([row("/a/m.mp3", "M", "B", "h"), row("/b/m.mp3", "M", "B", "h"), row("/c/n.mp3", "N", "C", "h")]);
  assert.deepEqual(marks.get("/a/m.mp3"), { format: "MP3", sameName: 0, sameContent: 3 });
  assert.deepEqual(marks.get("/c/n.mp3"), { format: "MP3", sameName: 0, sameContent: 3 });
});

test("the same artist with another title, or another artist with the same title, is not a namesake", () => {
  const marks = rowMarks([row("/x.mp3", "X", "A", "1"), row("/y.mp3", "Y", "A", "2"), row("/z.mp3", "X", "B", "3")]);
  assert.equal(marks.size, 0);
});

test("a row without identity is a namesake of every other same-name file", () => {
  const marks = rowMarks([row("C:\\m\\x.wav", "X", "A", null), row("C:\\m\\x.mp3", "X", "A", "1")]);
  assert.deepEqual(marks.get("C:\\m\\x.wav"), { format: "WAV", sameName: 2, sameContent: 0 });
  assert.deepEqual(marks.get("C:\\m\\x.mp3"), { format: "MP3", sameName: 2, sameContent: 0 });
});

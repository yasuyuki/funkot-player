import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./up-next.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, { loader: "ts", format: "esm" });
const { upNextItems, reservedBadge, addedPosition } = await import(`data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`);

const item = (id, origin = "manual") => ({ entry_id: id, path: `/m/${id}.mp3`, origin });
const t = { queuePreparing: "preparing", queuePrepared: "prepared", transitionIn: (time) => `in ${time}` };

test("Up next lists the prepared entry first, then every pending entry in order, automatic picks included", () => {
  const ids = upNextItems({ reserved: item("r"), pending: [item("a"), item("x", "automatic")] }).map((i) => i.entry_id);
  assert.deepEqual(ids, ["r", "a", "x"]);
});

test("without a prepared entry Up next is the pending entries, and without a queue it is empty", () => {
  assert.deepEqual(upNextItems({ reserved: null, pending: [item("a")] }).map((i) => i.entry_id), ["a"]);
  assert.deepEqual(upNextItems(null), []);
});

test("the first entry reads preparing, prepared, or the time left until the transition", () => {
  const reserved = item("r");
  assert.equal(reservedBadge({ reserved, pending: [], reserved_prepared: false }, t), "preparing");
  assert.equal(reservedBadge({ reserved, pending: [], reserved_prepared: true, reserved_swappable: false, transition_in_secs: 30 }, t), "prepared");
  assert.equal(reservedBadge({ reserved, pending: [], reserved_prepared: true, reserved_swappable: true, transition_in_secs: 165.9 }, t), "in 2:45");
});

test("the added position is the user's entry, not a later automatic pick of the same track", () => {
  const same = (id, origin) => ({ entry_id: id, path: "/m/same.mp3", origin });
  const queue = { reserved: item("r", "automatic"), pending: [same("added", "manual"), item("x", "automatic"), same("pick", "automatic")] };
  assert.equal(addedPosition(queue, "/m/same.mp3"), 2);
  assert.equal(addedPosition({ reserved: null, pending: [same("pick", "automatic")] }, "/m/same.mp3"), null);
});

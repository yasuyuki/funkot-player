import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { transformWithEsbuild } from "vite";

const sourceUrl = new URL("./observation-policy.ts", import.meta.url);
const source = await readFile(sourceUrl, "utf8");
const transformed = await transformWithEsbuild(source, sourceUrl.pathname, {
  loader: "ts",
  format: "esm",
});
const moduleUrl = `data:text/javascript;base64,${Buffer.from(transformed.code).toString("base64")}`;
const { observationSchedule } = await import(moduleUrl);

test("hidden document stops both polling and interpolation ticks in every phase", () => {
  for (const phase of ["idle", "starting", "playing", "paused", "stalled", "failed", "disconnected"]) {
    for (const paused of [false, true]) {
      for (const auditioning of [false, true]) {
        for (const skipPending of [false, true]) {
          assert.deepEqual(
            observationSchedule({ visible: false, phase, paused, auditioning, skipPending }),
            { pollMs: null, tickMs: null },
          );
        }
      }
    }
  }
});

test("visible active playback polls every 2s and ticks every 1s", () => {
  assert.deepEqual(
    observationSchedule({ visible: true, phase: "playing", paused: false, auditioning: false, skipPending: false }),
    { pollMs: 2000, tickMs: 1000 },
  );
});

test("visible paused, idle, and failed states poll every 5s without interpolation ticks", () => {
  for (const input of [
    { visible: true, phase: "paused", paused: true, auditioning: false, skipPending: false },
    { visible: true, phase: "playing", paused: true, auditioning: false, skipPending: false },
    { visible: true, phase: "idle", paused: false, auditioning: false, skipPending: false },
    { visible: true, phase: "failed", paused: false, auditioning: false, skipPending: false },
  ]) {
    assert.deepEqual(observationSchedule(input), { pollMs: 5000, tickMs: null });
  }
});

test("transient and pending states poll every 500ms without interpolation ticks", () => {
  for (const input of [
    { visible: true, phase: "starting", paused: false, auditioning: false, skipPending: false },
    { visible: true, phase: "stalled", paused: false, auditioning: false, skipPending: false },
    { visible: true, phase: "disconnected", paused: false, auditioning: false, skipPending: false },
    { visible: true, phase: "playing", paused: false, auditioning: true, skipPending: false },
    { visible: true, phase: "playing", paused: false, auditioning: false, skipPending: true },
  ]) {
    assert.deepEqual(observationSchedule(input), { pollMs: 500, tickMs: null });
  }
});

// Drives the real store through the orders of events in verification/library_list (#270).
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import { build, transform } from "esbuild";
import { compileModule } from "svelte/compiler";

const libDir = fileURLToPath(new URL(".", import.meta.url));

const runes = {
  name: "svelte-runes",
  setup(b) {
    b.onLoad({ filter: /\.svelte\.ts$/ }, async ({ path }) => {
      const { code } = await transform(await readFile(path, "utf8"), { loader: "ts", target: "esnext" });
      return { contents: compileModule(code, { filename: path, generate: "client" }).js.code, loader: "js" };
    });
    // The store starts as soon as its module loads, so the backend goes in first.
    b.onResolve({ filter: /^test:backend$/ }, () => ({ path: "backend", namespace: "test" }));
    b.onLoad({ filter: /.*/, namespace: "test" }, () => ({
      contents: 'import { installIpcForTesting } from "./tauri"; installIpcForTesting(globalThis.__testIpc);',
      resolveDir: libDir,
    }));
  },
};

const outDir = await mkdtemp(join(tmpdir(), "funkot-library-races-"));
const bundleFile = join(outDir, "store.mjs");
test.after(() => rm(outDir, { recursive: true, force: true }));
await build({
  stdin: {
    contents: 'import "test:backend"; export { store } from "./state.svelte";',
    resolveDir: libDir,
  },
  bundle: true,
  outfile: bundleFile,
  format: "esm",
  conditions: ["browser"],
  plugins: [runes],
});

globalThis.document = { visibilityState: "hidden", addEventListener() {} };
// Toasts and progress batches set timers; they must not keep this process open.
const { setTimeout: nodeSetTimeout } = globalThis;
globalThis.setTimeout = (...args) => nodeSetTimeout(...args).unref();

const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setImmediate(resolve));
};

const row = (path, change = {}) => ({
  path, title: path, artist: null, content_hash: `hash-${path}`, analyzed: false,
  is_funkot: true, label: null, added_order: 1, ...change,
});

let copies = 0;

/** A fresh store with "old" listed, and a backend whose slow answers the test gives. */
async function openStore() {
  const handlers = {};
  const scans = [];
  let scanId = 0;
  const saves = [];
  const pending = (list, args) => new Promise((resolve, reject) => list.push({ args, resolve, reject }));
  globalThis.__testIpc = {
    invoke(command, args) {
      if (command === "refresh_library") return pending(scans, args);
      if (["set_label", "set_folder_label", "undo_last_folder_label", "set_bars"].includes(command)) return pending(saves, args);
      if (command === "take_pending_import") {
        return Promise.resolve({ tracks: 0, skipped: 0, failed: 0, in_flight: false });
      }
      if (command === "get_locale") return Promise.resolve("en");
      if (command === "list_track_tags") return Promise.resolve({ revision: "1", tracks: [] });
      return Promise.reject(new Error(`not in this test: ${command}`));
    },
    listen(event, handler) {
      handlers[event] = (payload) => handler({ event, id: 1, payload });
      return Promise.resolve(() => {});
    },
  };
  const { store } = await import(`${pathToFileURL(bundleFile)}?copy=${++copies}`);
  const app = {
    store,
    scans,
    saves,
    async emit(event, payload) {
      handlers[event](payload);
      await settle();
    },
    async answerScan(...rows) {
      scans.shift().resolve({ rows, scanId: ++scanId, persistence_error: null });
      await settle();
    },
    async rescan() {
      void store.doRefreshLibrary();
      await settle();
      assert.equal(scans.length, 1);
    },
  };
  await settle();
  await app.answerScan(row("old"));
  assert.equal(scans.length, 0);
  assert.equal(store.library.get("old").label, null);
  return app;
}

test("a label saved during a scan stays when the older scan result lands", async () => {
  const app = await openStore();
  await app.rescan();
  const saved = app.store.doSetLabel("old", false);
  app.saves.shift().resolve(row("old", { label: false, is_funkot: false }));
  await saved;
  await app.answerScan(row("old"), row("new"));
  assert.equal(app.store.library.get("old").label, false);
  assert.equal(app.store.library.get("old").is_funkot, false);
  assert.ok(app.store.library.has("new"));

  // A scan that starts after the save is the authority again.
  await app.rescan();
  await app.answerScan(row("old", { label: true }));
  assert.equal(app.store.library.get("old").label, true);
});

test("a label still being saved stays when a scan result lands, and goes if the save fails", async () => {
  const app = await openStore();
  await app.rescan();
  const saved = app.store.doSetLabel("old", true);
  await app.answerScan(row("old"));
  assert.equal(app.store.library.get("old").label, true);
  app.saves.shift().reject(new Error("disk full"));
  await settle();
  await app.answerScan(row("old"));
  assert.equal(await saved, null);
  assert.equal(app.store.library.get("old").label, null);
});

test("clearing all labels during a scan is not undone by a label saved in it", async () => {
  const app = await openStore();
  await app.rescan();
  const saved = app.store.doSetLabel("old", true);
  app.saves.shift().resolve(row("old", { label: true }));
  await saved;
  globalThis.__testIpc.invoke = ((next) => (command, args) =>
    command === "clear_labels" ? Promise.resolve() : next(command, args))(globalThis.__testIpc.invoke);
  await app.store.doClearLabels();
  await app.answerScan(row("old"));
  assert.equal(app.store.library.get("old").label, null);
  assert.equal(app.scans.length, 1);
  await app.answerScan(row("old"));
});

test("an analysis row read before the label was saved updates the track and keeps the label", async () => {
  const app = await openStore();
  const progress = { done: 1, total: 1, name: "old", row: row("old", { analyzed: true, intro_bars: 8 }) };
  await app.emit("analysis-progress", progress);
  const saved = app.store.doSetLabel("old", false);
  app.saves.shift().resolve(row("old", { label: false, is_funkot: false }));
  await saved;
  await app.emit("analysis-done");
  const shown = app.store.library.get("old");
  assert.deepEqual([shown.analyzed, shown.intro_bars], [true, 8]);
  assert.deepEqual([shown.label, shown.is_funkot], [false, false]);
  await app.answerScan(row("old", { analyzed: true, label: false, is_funkot: false }));
});

test("the reload skipped during a scan runs after it, once, and asks for no analysis", async () => {
  const app = await openStore();
  await app.rescan();
  await app.emit("analysis-progress", { done: 1, total: 1, name: "old", row: row("old", { analyzed: true }) });
  await app.emit("analysis-done");
  assert.equal(app.scans.length, 1);
  await app.answerScan(row("old"));
  assert.equal(app.scans.length, 1);
  assert.deepEqual(app.scans[0].args, { kickAnalysis: false });
  await app.answerScan(row("old", { analyzed: true }));
  assert.equal(app.store.library.get("old").analyzed, true);
  assert.equal(app.scans.length, 0);
});

test("the owed reload also runs when the scan in front of it fails", async () => {
  const app = await openStore();
  await app.rescan();
  await app.emit("analysis-done");
  app.scans.shift().reject(new Error("folder unavailable"));
  await settle();
  assert.equal(app.scans.length, 1);
  await app.answerScan(row("old", { analyzed: true }));
  assert.equal(app.store.library.get("old").analyzed, true);
  assert.equal(app.scans.length, 0);
});

test("folder saves, bar corrections and undo survive delayed scan and analysis rows", async () => {
  const app = await openStore();
  await app.rescan();
  const folder = app.store.doSetFolderLabel("old", false);
  app.saves.shift().resolve({ count: 1, revision: 1, labels: { "hash-old": false } });
  await folder;
  await app.answerScan(row("old", { revision: 0 }));
  assert.equal(app.store.library.get("old").label, false);
  await app.rescan();
  const bars = app.store.doSetBars("old", 32, null);
  app.saves.shift().resolve(row("old", { revision: 2, label: false, intro_bars: 32 }));
  await bars;
  await app.answerScan(row("old", { revision: 1, label: false, intro_bars: 8 }));
  assert.equal(app.store.library.get("old").intro_bars, 32);
  await app.rescan();
  const undo = app.store.doUndoLastFolderLabel();
  app.saves.shift().resolve({ count: 1, revision: 3, labels: { "hash-old": null } });
  await undo;
  await app.answerScan(row("old", { revision: 2, label: false }));
  await app.emit("analysis-progress", { done: 1, total: 1, name: "old", row: row("old", { revision: 1 }) });
  await app.emit("analysis-done");
  const shown = app.store.library.get("old");
  assert.deepEqual([shown.label, shown.intro_bars, shown.revision], [null, 32, 3]);
});

test("an earlier scan ID cannot replace a newer list", async () => {
  const app = await openStore();
  await app.rescan();
  await app.answerScan(row("old"), row("new"));
  await app.rescan();
  app.scans.shift().resolve({ rows: [row("old")], scanId: 1, persistence_error: null });
  await settle();
  assert.ok(app.store.library.has("new"));
});

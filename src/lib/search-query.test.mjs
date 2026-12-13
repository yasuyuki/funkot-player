import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { transform } from "esbuild";

// search-query.ts imports tag-filter.ts; both are bundled into one module for the test.
const load = async (name) => (await transform(await readFile(new URL(name, import.meta.url), "utf8"), { loader: "ts", format: "esm", target: "esnext" })).code;
const filterCode = await load("./tag-filter.ts");
const filterUrl = `data:text/javascript,${encodeURIComponent(filterCode)}`;
const queryCode = (await load("./search-query.ts")).replace(/from\s*["']\.\/tag-filter["']/, `from "${filterUrl}"`);
const Q = await import(`data:text/javascript,${encodeURIComponent(queryCode)}`);
const { buildTagIndex } = await import(filterUrl);
const entryCode = await load("./tag-entry.ts");
const E = await import(`data:text/javascript,${encodeURIComponent(entryCode)}`);

const tag = (kind, value) => ({ key: `${kind}:${value.toLowerCase()}`, kind, value, origin: "embedded" });
const st = (effective, extra = {}) => ({ content_hash: extra.hash, effective, manual: { year: extra.year ?? { mode: "auto" }, manual_additions: [], suppressed_auto_tags: [] }, metadata_status: extra.status ?? "ready" });
const lib = [
  ["A", "Signal", [tag("year", "2015"), tag("tag", "日本人トラックメーカー"), tag("tag", "アニソンremix")]],
  ["B", "Parade", [tag("year", "2016"), tag("tag", "日本人トラックメーカー"), tag("tag", "アニソンremix")]],
  ["C", "Flash", [tag("year", "2015"), tag("tag", "日本人トラックメーカー")]],
  ["D", "Radio", [tag("year", "2014"), tag("tag", "アニソンremix")]],
  ["E", "Siren 2015", [tag("tag", "2015"), tag("tag", "日本人トラックメイカー")]],
  ["F", "Quiet", []],
];
const rows = lib.map(([p]) => ({ path: p, content_hash: p }));
const index = buildTagIndex(rows, { tracks: Object.fromEntries(lib.map(([p, , e]) => [p, st(e, { hash: p })])) });
const searchable = lib.map(([p, title]) => ({ path: p, hay: Q.textHaystack(title, "", `${p}.mp3`) }));
const count = Q.counter(index, searchable);
const result = (q) => searchable.filter((r) => Q.matches(index, r, Q.active(q))).map((r) => r.path);
const year = (v) => ({ key: `year:${v}`, kind: "year", value: v });
const t = (v) => ({ key: `tag:${v.toLowerCase()}`, kind: "tag", value: v });
const q0 = Q.emptyQuery;
const with_ = (...tags) => tags.reduce(Q.addTag, q0);

test("two years join with OR and AND the tags (decision 1)", () => {
  const q = with_(year("2015"), year("2016"), t("日本人トラックメーカー"), t("アニソンremix"));
  assert.deepEqual(result(q), ["A", "B"]);
  assert.deepEqual(result({ ...q, mode: "any" }), ["A", "B", "C", "D"]);
  assert.deepEqual(result(with_(year("2015"), year("2016"))), ["A", "B", "C"]);
});

test("a year and a same-named tag are different conditions", () => {
  assert.deepEqual(result(with_(year("2015"))), ["A", "C"]);
  assert.deepEqual(result(with_(t("2015"))), ["E"]);
  const opts = Q.searchOptions("2015", q0, index, count, count);
  assert.deepEqual(opts.filter((o) => o.kind !== "text").map((o) => o.key), ["year:2015", "tag:2015"]);
  assert.equal(opts.find((o) => o.kind === "text").total, 1);
});

test("text keeps the existing contract: case-insensitive substring of title, artist or file name", () => {
  assert.deepEqual(result(Q.setText(q0, "siren")), ["E"]);
  assert.deepEqual(result(Q.setText(q0, "d.mp3")), ["D"]);
});

test("pausing leaves a condition in place but out of the result and every count (decision 2)", () => {
  const q = with_(year("2015"), year("2016"), t("日本人トラックメーカー"), t("アニソンremix"));
  const p = Q.togglePaused(q, "year:2016");
  assert.deepEqual(result(p), ["A"]);
  assert.deepEqual(Q.conditions(p).map((c) => [c.key, c.paused]), [["year:2015", false], ["year:2016", true], ["tag:日本人トラックメーカー", false], ["tag:アニソンremix", false]]);
  const p2 = Q.togglePaused(p, "tag:アニソンremix");
  assert.deepEqual(result(p2), ["A", "C"]);
  assert.deepEqual(result(Q.togglePaused(Q.togglePaused(p2, "year:2016"), "tag:アニソンremix")), result(q));
  // a paused condition is not counted by "after" either
  const opts = Q.searchOptions("アニソン", Q.togglePaused(with_(year("2015")), "year:2015"), index, count, count);
  assert.equal(opts[0].after, null);
  // all paused: the whole library
  assert.equal(result(Q.togglePaused(with_(year("2014")), "year:2014")).length, 6);
});

test("paused yearUnset and paused text", () => {
  const q = Q.setYearUnset(Q.setText(q0, "a"), true);
  assert.deepEqual(result(q), []);
  assert.deepEqual(result(Q.togglePaused(q, "unset")), result(Q.setText(q0, "a")));
  assert.deepEqual(result(Q.togglePaused(q, "text")), ["E", "F"]);
});

test("zero results: yearUnset with a year is explained and fixed by pausing, not by dropping", () => {
  const q = Q.setYearUnset(with_(year("2015")), true);
  assert.deepEqual(result(q), []);
  const z = Q.zeroResult(q, count);
  assert.equal(z.reason, "unsetVsYear");
  assert.deepEqual(z.fixes.map((f) => [f.kind, f.key, f.count]), [["pause", "unset", 2], ["pause", "year:2015", 2]]);
  const z2 = Q.zeroResult(with_(year("2014"), t("日本人トラックメーカー")), count);
  assert.equal(z2.reason, "none");
  assert.ok(z2.fixes.some((f) => f.kind === "any" && f.count === 4));
  assert.ok(z2.fixes.every((f) => f.count > 0));
});

test("near spellings are offered as separate tags", () => {
  const opts = Q.searchOptions("日本人トラックメ", q0, index, count, count);
  const tags = opts.filter((o) => o.kind === "tag");
  assert.deepEqual(tags.map((o) => o.value).sort(), ["日本人トラックメイカー", "日本人トラックメーカー"]);
  assert.equal(tags.find((o) => o.value === "日本人トラックメイカー").similarTo, "日本人トラックメーカー");
});

test("tag entry: existing first, new last and not preselected (#199 B)", () => {
  const library = [{ key: "tag:コール", value: "コール", count: 533 }, { key: "tag:pop", value: "POP", count: 9 }];
  const draft = { add: new Map(), remove: new Map() };
  const o = E.tagEntryOptions("コー", library, new Map(), 1, draft);
  assert.deepEqual(o.map((x) => x.kind), ["existing", "new"]);
  assert.equal(E.defaultTagOption(o), 0);
  // only attached tags match: nothing is preselected
  const has = E.tagEntryOptions("コー", library, new Map([["tag:コール", 1]]), 1, draft);
  assert.equal(E.defaultTagOption(has), -1);
  // nothing matches: the new tag is the only option and may be taken
  const fresh = E.tagEntryOptions("コーラス隊", library, new Map(), 1, draft);
  assert.deepEqual(fresh.map((x) => x.kind), ["new"]);
  assert.equal(E.defaultTagOption(fresh), 0);
  // ASCII case is one tag: no new "pop"
  assert.ok(!E.tagEntryOptions("pop", library, new Map(), 1, draft).some((x) => x.kind === "new"));
  assert.equal(E.tagKey(" Ｐop ".normalize("NFKC")), "tag:pop");
  // a tag on some of the edited tracks reports how many
  assert.equal(E.tagEntryOptions("コー", library, new Map([["tag:コール", 2]]), 4, draft)[0].partial, 2);
});

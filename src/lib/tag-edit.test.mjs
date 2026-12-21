import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { transform } from "esbuild";

const source = await readFile(new URL("./tag-edit.ts", import.meta.url), "utf8");
const code = (await transform(source, { loader: "ts", format: "esm", target: "esnext" })).code;
const mod = await import(`data:text/javascript,${encodeURIComponent(code)}`);

test("tag targets keep only resolved content hashes and patch omits no-change year", () => {
  const snapshot = { tracks: { "/a": { content_hash: "h" }, "/b": { content_hash: null } } };
  assert.deepEqual(mod.tagTargets([{ path: "/a", content_hash: "h" }, { path: "/b", content_hash: null }], snapshot), [{ path: "/a", expected_hash: "h" }]);
  assert.deepEqual(mod.tagPatch(undefined, [], []), {});
  assert.deepEqual(mod.tagPatch({ mode: "unset" }, ["x"], []), { year_change: { mode: "unset" }, add: ["x"] });
});

test("tag summary uses backend keys and counts each state once", () => {
  const tag = { key: "tag:pop", kind: "tag", value: "Pop", origin: "embedded" };
  assert.deepEqual(mod.summarizeTags([{ effective: [tag, tag] }, { effective: [tag, { key: "tag:x", kind: "tag", value: "x", origin: "manual" }] }]), [{ tag, count: 2 }, { tag: { key: "tag:x", kind: "tag", value: "x", origin: "manual" }, count: 1 }]);
});

test("visible tag selection and queue gate remain independent, preserving hidden queue selection", () => {
  const rows = [
    {path:"a",content_hash:"a",analyzed:true,is_funkot:true},
    {path:"b",content_hash:"b",analyzed:true,is_funkot:false},
    {path:"c",content_hash:"c",analyzed:false,is_funkot:false},
  ];
  const selected = new Set(["a","b","c"]);
  assert.deepEqual(mod.tagEditSelection(rows.slice(1),selected),rows.slice(1));
  assert.deepEqual(mod.enqueueSelection(rows,selected,false),["a","c"]);
  assert.deepEqual(mod.enqueueSelection(rows,selected,true),["a","b","c"]);
  const frozen=mod.tagEditSelection(rows.slice(1),selected);
  selected.clear();
  assert.deepEqual(frozen,rows.slice(1));
});

test("stale snapshot identity cannot be used as an editing target", () => {
  assert.deepEqual(mod.tagTargets([{path:"a",content_hash:"new"}],{tracks:{a:{content_hash:"old"}}}),[]);
});

test("an embedded genre and a typed value are one tag, apart from the same-looking year", () => {
  const embedded={key:"tag:pop",kind:"tag",value:"Pop",origin:"embedded"};
  const manual={...embedded,origin:"manual"};
  const result=mod.summarizeTags([{effective:[embedded,{key:"year:2024",kind:"year",value:"2024",origin:"embedded"}]},{effective:[manual,{key:"tag:2024",kind:"tag",value:"2024",origin:"manual"}]}]);
  assert.deepEqual(result.map(x=>x.tag.key),["tag:2024","tag:pop"]);
  assert.equal(result.find(x=>x.tag.key==="tag:pop").tag.origin,"both");
  assert.equal(embedded.origin,"embedded");
});

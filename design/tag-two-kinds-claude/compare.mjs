// Measures #173 "Liner Proof" (Claude, 5a19826) and this proposal with the same generic DOM
// probes at the same viewports. Run from this directory:
//   node compare.mjs <path-to-node_modules/playwright> <dir of design/search-detail-tags-claude at 5a19826>
// Data differs (the #173 data has three tag kinds), so counts of tracks are not compared.
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { resolve, join } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2] || "playwright");
const oldDir = process.argv[3];
const pairs = [
  ["「2015」入力中", "a-amb", "type-2015"],
  ["3条件AND", "a", "three"],
  ["9条件", "eight", "nine"],
  ["9条件の管理面", "eight-edit", "nine-sheet"],
  ["曲の詳細", "detail", "detail"],
  ["単曲のタグ編集（＋1−1）", "edit", "edit"],
  ["大量タグの編集（#173は46件、新案は114件）", "many", "edit-many"],
  ["複数曲の一括編集", "batch", "batch"],
  ["競合→再読込後", "stale-reloaded", "stale-reloaded"],
];
const sets = [{ tag: "desktop", vp: { width: 1280, height: 900 } }, { tag: "narrow", vp: { width: 412, height: 915 }, touch: true }];
const probe = () => {
  const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth && cs.visibility !== "hidden" && !e.closest(".demo, #demo, [class*='demo']") && !(e.closest("details:not([open])") && !e.closest("summary")); };
  const ctl = [...document.querySelectorAll("button, input:not([type=hidden]), select, [role=option], summary, a[href]")].filter(vis);
  // visible text, demo excluded
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let text = "";
  for (let n; (n = walker.nextNode());) { const p = n.parentElement; if (p && vis(p)) text += n.textContent; }
  text = text.replace(/\s+/g, "");
  const kind = (text.match(/ジャンル|任意|種類|手動|埋め込み|ファイルから|自動|由来/g) || []).length;
  const row = [...document.querySelectorAll("li.row")].find(vis);
  const title = row && row.querySelector(".row-main");
  return { controls: ctl.length, chars: text.length, kindWords: kind, rowTop: row ? Math.round(row.getBoundingClientRect().top) : null, titleW: title ? Math.round(title.getBoundingClientRect().width) : null };
};

const browser = await chromium.launch();
const out = [];
for (const set of sets) {
  const ctx = await browser.newContext({ viewport: set.vp, hasTouch: !!set.touch, isMobile: !!set.touch, reducedMotion: "reduce" });
  const page = await ctx.newPage();
  for (const [name, o, n] of pairs) {
    const row = { set: set.tag, name };
    for (const [k, dir, s, wait] of [["old", oldDir, o, o.startsWith("stale") ? 1600 : 500], ["new", ".", n, 500]]) {
      await page.goto(`${pathToFileURL(resolve(join(dir, "index.html"))).href}?capture=1&s=${s}`);
      await page.evaluate(() => document.fonts.ready);
      await page.waitForTimeout(wait);
      row[k] = await page.evaluate(probe);
    }
    out.push(row);
  }
  await ctx.close();
}
await browser.close();
mkdirSync("compare", { recursive: true });
writeFileSync("compare/metrics.json", JSON.stringify(out, null, 2));
const cell = (a, b) => (a === b ? `${a}` : `${a} → **${b}**`);
let md = "# #173 Liner Proof（Claude）と新案の同条件比較\n\n`compare.mjs` が同じ viewport で両方の状態を開き、同じ DOM の測り方で数えた。\n\n" +
  "- 操作できる要素：画面内に見えるボタン・入力・候補・開閉の数（デモ帯を除く）\n- 見える文字数：画面内に見える文字の数（空白を除く）。視線の負荷の目安\n" +
  "- 種類・出所の語：「ジャンル」「任意」「種類」「手動」「埋め込み」「ファイルから」「自動」「由来」が画面に出た回数\n- 一覧の上端・曲名の幅：最初に見える行\n\n";
for (const set of sets) {
  md += `## ${set.tag} ${set.vp.width}×${set.vp.height}\n\n| 状態 | 操作できる要素 | 見える文字数 | 種類・出所の語 | 一覧の上端 | 曲名の幅 |\n| --- | --- | --- | --- | --- | --- |\n`;
  for (const r of out.filter((x) => x.set === set.tag))
    md += `| ${r.name} | ${cell(r.old.controls, r.new.controls)} | ${cell(r.old.chars, r.new.chars)} | ${cell(r.old.kindWords, r.new.kindWords)} | ${cell(r.old.rowTop ?? "—", r.new.rowTop ?? "—")} | ${cell(r.old.titleW ?? "—", r.new.titleW ?? "—")} |\n`;
  md += "\n";
}
writeFileSync("compare/metrics.md", md);
console.log(md);

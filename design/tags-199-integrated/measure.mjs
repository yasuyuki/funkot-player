// node measure.mjs <path-to-playwright> <dir-with-the-three-#198-prototypes>
// Measures the three #198 prototypes and this candidate the same way, in the same states.
// Prepare the comparison directory from the fixed commits, for example:
//   git archive cf582d6 design/tag-two-kinds-claude | tar -x -C <dir>
//   git archive 42e4fe4 design/tags-198-codex       | tar -x -C <dir>
//   git archive ebeb098 design/proposal-198-agy     | tar -x -C <dir>
// Per state: controls and visible characters outside the track list (what the screen adds
// on top of the list), the list's first-row y, and the list row width while a track is open.
// Different synthetic libraries give different result counts; those are not compared.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2]);
const base = process.argv[3];
const P = {
  claude: { file: join(base, "design/tag-two-kinds-claude/index.html"), rows: "#rows > li", demo: "#demo" },
  codex: { file: join(base, "design/tags-198-codex/index.html"), rows: "#rows [data-id]", demo: null },
  agy: { file: join(base, "design/proposal-198-agy/index.html"), rows: "#rows .row, .rows .row", demo: "#demo" },
  integrated: { file: join(here, "index.html"), rows: "#rows > li", demo: "#demo" },
};
const viaState = (name, s, extra = "") => async (page) => { await page.goto(`${pathToFileURL(P[name].file).href}?s=${s}${extra}`); await page.waitForTimeout(400); };
const codexChoose = async (page, key) => { await page.locator("#query").fill(key.slice(key.indexOf(":") + 1)); await page.locator(`#choices button[data-key="${key}"]`).click(); };
const codexOpen = async (page) => { await page.goto(pathToFileURL(P.codex.file).href); await page.waitForSelector("#rows [data-id]"); };
const CODEX_NINE = ["year:2015", "tag:pop", "tag:dawn", "tag:live edit", "tag:square-wave bass", "tag:vocal cut", "tag:2015", "tag:festival recording", "tag:rare press"];
const STATES = {
  "2015 入力中": { claude: viaState("claude", "type-2015"), agy: viaState("agy", "search-disambig"), integrated: viaState("integrated", "type-2015"), codex: async (p) => { await codexOpen(p); await p.locator("#query").fill("2015"); } },
  "3条件 AND": { claude: viaState("claude", "three"), agy: viaState("agy", "search-3and"), integrated: viaState("integrated", "three"),
    codex: async (p) => { await codexOpen(p); for (const k of ["year:2015", "tag:日本人トラックメーカー", "tag:アニソンremix"]) await codexChoose(p, k); } },
  "9条件（一覧）": { claude: viaState("claude", "nine"), integrated: viaState("integrated", "nine"),
    agy: async (p) => { await viaState("agy", "search-9cond")(p); await p.keyboard.press("Escape"); await p.waitForTimeout(150); },
    codex: async (p) => { await codexOpen(p); for (const k of CODEX_NINE) await codexChoose(p, k); } },
  "9条件の管理面": { claude: viaState("claude", "nine-sheet"), agy: viaState("agy", "search-9cond"), integrated: viaState("integrated", "nine-sheet"),
    codex: async (p) => { await codexOpen(p); for (const k of CODEX_NINE) await codexChoose(p, k); await p.locator("#conditions").click(); } },
  "曲の詳細": { claude: viaState("claude", "detail"), agy: viaState("agy", "detail"), integrated: viaState("integrated", "detail"),
    codex: async (p) => { await codexOpen(p); await p.locator('#rows [data-id="0"]').click(); } },
  "単曲のタグ編集": { claude: viaState("claude", "edit"), agy: viaState("agy", "edit-single"), integrated: viaState("integrated", "edit"),
    codex: async (p) => { await codexOpen(p); await p.locator('#rows [data-id="0"]').click(); await p.locator("#edit").click(); } },
  "複数曲の一括編集": { claude: viaState("claude", "batch"), agy: viaState("agy", "edit-bulk"), integrated: viaState("integrated", "batch"),
    codex: async (p) => { await codexOpen(p); await p.locator("#selectRows").click(); await p.locator('[data-pick="0"]').check(); await p.locator('[data-pick="2"]').check(); await p.locator("#bulk").click(); } },
};
const VIEWS = [
  { name: "desktop", viewport: { width: 1280, height: 900 } },
  { name: "narrow", viewport: { width: 412, height: 915 }, touch: true },
];

function measure({ rows, demo }) {
  const inView = (r) => r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
  const shown = (el) => { for (let e = el; e && e !== document.documentElement; e = e.parentElement) { const s = getComputedStyle(e); if (s.display === "none" || s.visibility === "hidden" || Number(s.opacity) === 0) return false; } return true; };
  const excluded = (el) => (demo && el.closest(demo)) || el.closest(rows);
  // a modal dialog makes everything behind it inert: count only inside it
  const modal = [...document.querySelectorAll("dialog[open]")].find((d) => d.matches(":modal"));
  const scope = modal || document;
  const ctl = [...scope.querySelectorAll("button, input:not([type=hidden]), select, textarea, a[href], summary, [role=option], [role=menuitem], [role=checkbox], [role=radio]")]
    .filter((e) => !excluded(e) && shown(e) && inView(e.getBoundingClientRect()) && !e.disabled);
  let chars = 0;
  const w = document.createTreeWalker(scope === document ? document.body : scope, NodeFilter.SHOW_TEXT);
  for (let n; (n = w.nextNode());) {
    const t = n.textContent.replace(/\s+/g, ""); if (!t) continue;
    const el = n.parentElement; if (!el || excluded(el) || !shown(el) || el.closest("script,style,select")) continue;
    const range = document.createRange(); range.selectNodeContents(n);
    if (![...range.getClientRects()].some(inView)) continue;
    chars += t.length;
  }
  const rowEls = [...document.querySelectorAll(rows)].filter((e) => shown(e) && e.getBoundingClientRect().height > 0);
  const first = rowEls[0]?.getBoundingClientRect();
  const visibleRows = rowEls.filter((e) => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; }).length;
  return { controls: ctl.length, chars, firstRowTop: first && first.top < innerHeight ? Math.round(first.top) : null, rowWidth: first ? Math.round(first.width) : null, fullRows: visibleRows, overflowX: document.documentElement.scrollWidth - innerWidth };
}

const browser = await chromium.launch();
const out = [];
for (const v of VIEWS) {
  const ctx = await browser.newContext({ viewport: v.viewport, hasTouch: !!v.touch, isMobile: !!v.touch });
  for (const [state, byP] of Object.entries(STATES)) {
    for (const name of ["claude", "codex", "agy", "integrated"]) {
      const page = await ctx.newPage();
      let m, error;
      try { await byP[name](page); await page.evaluate(() => document.fonts.ready); await page.waitForTimeout(200); m = await page.evaluate(measure, P[name]); }
      catch (e) { error = String(e).split("\n")[0]; }
      out.push({ view: v.name, state, proposal: name, ...(m || {}), ...(error ? { error } : {}) });
      await page.close();
    }
  }
  await ctx.close();
}
await browser.close();
mkdirSync(join(here, "compare"), { recursive: true });
writeFileSync(join(here, "compare/metrics.json"), JSON.stringify(out, null, 1));
const names = ["claude", "codex", "agy", "integrated"];
let md = "| 画面 | 状態 | 一覧外の操作数 C/X/A/統合 | 一覧外の見える文字 C/X/A/統合 | 一覧の先頭行 y C/X/A/統合 | 行の幅 C/X/A/統合 |\n|---|---|---|---|---|---|\n";
for (const v of VIEWS) for (const state of Object.keys(STATES)) {
  const r = names.map((n) => out.find((o) => o.view === v.name && o.state === state && o.proposal === n));
  const f = (k) => r.map((x) => (x.error ? "err" : x[k] ?? "—")).join(" / ");
  md += `| ${v.name} | ${state} | ${f("controls")} | ${f("chars")} | ${f("firstRowTop")} | ${f("rowWidth")} |\n`;
}
writeFileSync(join(here, "compare/metrics.md"), md);
console.log(md);
for (const o of out.filter((o) => o.error)) console.log("error", o.view, o.state, o.proposal, o.error);

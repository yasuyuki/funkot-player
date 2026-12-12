// node capture.mjs <path-to-playwright> [state ...]
// Takes every state at 1280x900 (desktop) and 412x915 (touch), plus 200% text, a short
// viewport (soft keyboard stand-in) and dark. Writes shots/<viewport>-<state>.png and
// shots/capture-log.json with page errors and horizontal overflow per shot.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2]);
const only = process.argv.slice(3);
const out = join(here, "shots");
mkdirSync(out, { recursive: true });
const url = (s, extra = "") => `${pathToFileURL(join(here, "index.html")).href}?s=${s}&fast=1${extra}`;

const BOTH = ["base", "type-2015", "three", "three-sheet", "nine", "nine-sheet", "zero", "zero-proposal", "unset",
  "detail", "detail-flac", "detail-copy", "detail-tech", "detail-many", "detail-many-all", "detail-bare", "detail-long", "detail-conflict", "detail-pending",
  "edit", "edit-typing", "edit-year", "edit-many", "edit-many-find", "batch", "batch-menu", "batch-changes",
  "fail", "busy", "stale", "stale-reloaded", "identity", "readonly", "saved", "saved-out", "noop", "type-pop", "type-similar", "type-anison"];
const SETS = [
  { name: "desktop", viewport: { width: 1280, height: 900 }, states: BOTH },
  { name: "narrow", viewport: { width: 412, height: 915 }, touch: true, states: BOTH },
  { name: "text200", viewport: { width: 412, height: 915 }, touch: true, text200: true, states: ["three", "nine-sheet", "detail", "edit", "batch-changes", "stale-reloaded"] },
  { name: "desktop-text200", viewport: { width: 1280, height: 900 }, text200: true, states: ["three", "edit", "batch-changes"] },
  { name: "narrow-kbd", viewport: { width: 412, height: 560 }, touch: true, states: ["type-2015", "edit-typing", "edit", "stale"] },
  { name: "desktop-dark", viewport: { width: 1280, height: 900 }, dark: true, states: ["three", "edit", "batch-menu"] },
];

const browser = await chromium.launch();
const log = [];
for (const set of SETS) {
  const ctx = await browser.newContext({ viewport: set.viewport, hasTouch: !!set.touch, isMobile: !!set.touch, deviceScaleFactor: 1, colorScheme: set.dark ? "dark" : "light" });
  for (const s of set.states) {
    if (only.length && !only.includes(s)) continue;
    const page = await ctx.newPage();
    const errors = [];
    page.on("pageerror", (e) => errors.push(String(e)));
    await page.goto(url(s));
    try { await page.evaluate(() => window.__ready); } catch (e) { errors.push(String(e).split("\n")[0]); }
    if (set.text200) await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; document.body.style.fontSize = "30px"; window.dispatchEvent(new Event("resize")); });
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(150);
    const overflow = await page.evaluate(() => {
      const doc = document.documentElement.scrollWidth - window.innerWidth;
      const boxes = [...document.querySelectorAll(".panel, .p-body, .p-foot, .sheet, .suggest, .query, .results")].filter((e) => e.offsetParent).map((e) => ({ c: e.className, over: e.scrollWidth - e.clientWidth })).filter((x) => x.over > 1);
      return { doc, boxes };
    });
    const file = `${set.name}-${s}.png`;
    await page.screenshot({ path: join(out, file) });
    log.push({ file, errors, overflow });
    await page.close();
  }
  await ctx.close();
}
await browser.close();
writeFileSync(join(out, "capture-log.json"), JSON.stringify(log, null, 1));
const bad = log.filter((l) => l.errors.length || l.overflow.doc > 0 || l.overflow.boxes.length);
console.log(`${log.length} shots, ${bad.length} with errors or overflow`);
for (const b of bad) console.log(b.file, JSON.stringify(b.errors), JSON.stringify(b.overflow));

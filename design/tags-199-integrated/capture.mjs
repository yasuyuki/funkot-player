// node capture.mjs <path-to-playwright> [state ...]
// Takes every state at 1280x900 (desktop) and 412x915 (touch), plus 200% text, a short
// viewport (soft keyboard stand-in) and dark. Writes shots/<viewport>-<state>.png and
// shots/capture-log.json with page errors, horizontal overflow and clipped text per shot.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";
import { enlargeText, clippedText } from "./textzoom.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2]);
const only = process.argv.slice(3);
const out = join(here, "shots");
mkdirSync(out, { recursive: true });
const url = (s, extra = "") => `${pathToFileURL(join(here, "index.html")).href}?s=${s}&fast=1${extra}`;

const BOTH = ["base", "type-2015", "three", "three-sheet", "nine", "nine-sheet", "zero", "years-or", "years-or-sheet", "paused", "zero-unset", "unset", "queued-row", "queued-detail",
  "detail", "detail-flac", "detail-copy", "detail-tech", "detail-many", "detail-many-all", "detail-bare", "detail-long", "detail-conflict", "detail-pending",
  "edit", "edit-typing", "edit-new-tag", "edit-year", "edit-many", "edit-many-find", "batch", "batch-menu", "batch-changes",
  "fail", "busy", "stale", "stale-reloaded", "identity", "readonly", "saved", "saved-out", "noop", "type-pop", "type-similar", "type-anison"];
const TEXT200 = ["three", "nine-sheet", "paused", "zero", "zero-unset", "detail", "detail-long", "detail-many-all", "queued-detail", "edit", "edit-typing", "edit-year", "edit-many", "batch-changes", "batch-menu", "fail", "stale-reloaded", "identity", "readonly"];
const SETS = [
  { name: "desktop", viewport: { width: 1280, height: 900 }, states: [...BOTH, "wide-detail"] },
  { name: "narrow", viewport: { width: 412, height: 915 }, touch: true, states: BOTH },
  { name: "text200", viewport: { width: 412, height: 915 }, touch: true, text200: true, states: TEXT200 },
  { name: "desktop-text200", viewport: { width: 1280, height: 900 }, text200: true, states: TEXT200 },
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
    await page.evaluate(() => document.fonts.ready);
    if (set.text200) await enlargeText(page, 2);
    await page.waitForTimeout(150);
    const overflow = await page.evaluate(() => {
      const doc = document.documentElement.scrollWidth - window.innerWidth;
      const boxes = [...document.querySelectorAll(".panel, .p-body, .p-foot, .sheet, .suggest, .query, .results")].filter((e) => e.offsetParent).map((e) => ({ c: e.className, over: e.scrollWidth - e.clientWidth })).filter((x) => x.over > 1);
      return { doc, boxes };
    });
    const clipped = await clippedText(page);
    const file = `${set.name}-${s}.png`;
    await page.screenshot({ path: join(out, file) });
    log.push({ file, errors, overflow, clipped });
    await page.close();
  }
  await ctx.close();
}
await browser.close();
writeFileSync(join(out, "capture-log.json"), JSON.stringify(log, null, 1));
const bad = log.filter((l) => l.errors.length || l.overflow.doc > 0 || l.overflow.boxes.length || l.clipped.length);
console.log(`${log.length} shots, ${bad.length} with errors or overflow`);
for (const b of bad) console.log(b.file, JSON.stringify(b.errors), JSON.stringify(b.overflow), JSON.stringify(b.clipped.slice(0, 6)));

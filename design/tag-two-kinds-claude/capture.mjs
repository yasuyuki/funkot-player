// Renders the prototype's states to PNG. Run from this directory:
//   node capture.mjs <path-to-node_modules/playwright> [state ...]
// The page loads Google Fonts, so it needs network access.
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2] || "playwright");
const only = process.argv.slice(3);
const page0 = pathToFileURL(resolve("index.html")).href;
mkdirSync("shots", { recursive: true });

const all = ["base", "type-2015", "type-jp", "type-anison", "type-pop", "three", "three-sheet", "eight", "nine", "nine-sheet", "zero", "two-years", "two-years-proposal", "unset",
  "detail", "detail-tech", "detail-conflict", "detail-many", "detail-many-all", "detail-copy", "detail-bare", "detail-long",
  "edit", "edit-year", "edit-many", "edit-many-find", "batch", "batch-menu", "fail", "stale", "stale-reloaded", "identity", "readonly", "saved", "saved-out"];
const states = only.length ? only : all;
const sets = [
  { tag: "desktop", vp: { width: 1280, height: 900 }, dpr: 1, s: states },
  { tag: "narrow", vp: { width: 412, height: 915 }, dpr: 2, touch: true, s: states },
  // soft keyboard shown: the 412px viewport loses ~355px of height
  { tag: "narrow-kbd", vp: { width: 412, height: 560 }, dpr: 2, touch: true, s: ["type-2015", "type-anison", "edit", "edit-many-find"].filter((s) => states.includes(s)) },
  // 200% text on a 1280x900 window is a 640x450 CSS viewport
  { tag: "zoom200", vp: { width: 640, height: 450 }, dpr: 2, s: ["three", "type-2015", "nine-sheet", "detail", "edit", "batch-menu", "stale"].filter((s) => states.includes(s)) },
  { tag: "desktop-dark", vp: { width: 1280, height: 900 }, dpr: 1, theme: "dark", s: ["three", "edit"].filter((s) => states.includes(s)) },
];

const browser = await chromium.launch();
const errors = [];
const overflow = [];
for (const set of sets) {
  const ctx = await browser.newContext({ viewport: set.vp, deviceScaleFactor: set.dpr, hasTouch: !!set.touch, isMobile: !!set.touch, reducedMotion: "reduce" });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(`${set.tag}: ${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") errors.push(`${set.tag}: ${m.text()}`); });
  for (const s of set.s) {
    await page.goto(`${page0}?capture=1&s=${s}${set.theme ? "&theme=" + set.theme : ""}`);
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(450);
    await page.evaluate(() => { document.querySelector(".row.is-open")?.scrollIntoView({ block: "nearest" }); });
    const ov = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    if (ov > 0) overflow.push(`${set.tag}-${s}: ${ov}px`);
    await page.screenshot({ path: `shots/${set.tag}-${s}.png` });
  }
  await ctx.close();
}
await browser.close();
writeFileSync("shots/capture-log.json", JSON.stringify({ errors, overflow }, null, 2));
console.log(JSON.stringify({ shots: sets.reduce((n, s) => n + s.s.length, 0), errors, overflow }));

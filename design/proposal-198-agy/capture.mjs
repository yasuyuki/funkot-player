// Screenshot capture & metrics measurement for Issue #198 ("Overprint Two-Plate" / agy).
// Usage: node capture.mjs [path-to-playwright]
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);
const pwPath = process.argv[2] || path.resolve(process.cwd(), "../../node_modules/playwright");
const fallbackPw = "C:/Users/flame/work/funkot-player/node_modules/playwright";
const { chromium } = require(fs.existsSync(pwPath) ? pwPath : fallbackPw);

const dir = path.dirname(new URL(import.meta.url).pathname).replace(/^\/([A-Za-z]:)/, "$1");
const shotsDir = path.join(dir, "shots");
fs.mkdirSync(shotsDir, { recursive: true });
const baseUrl = pathToFileURL(path.join(dir, "index.html")).href;

const SCENARIOS = [
  "base",
  "search-basic",
  "search-disambig",
  "search-pop",
  "search-3and",
  "search-9cond",
  "search-zero",
  "detail",
  "detail-tech",
  "detail-many",
  "edit-single",
  "edit-year-conflict",
  "edit-many",
  "edit-bulk",
  "edit-conflict",
];

async function measureState(page) {
  return page.evaluate(() => {
    const row = document.querySelector(".row");
    const firstRowTop = row ? Math.round(row.getBoundingClientRect().top) : null;
    const rows = [...document.querySelectorAll(".row")];
    const resultsBox = document.querySelector("#results")?.getBoundingClientRect();
    const fullRows = resultsBox
      ? rows.filter((r) => {
          const b = r.getBoundingClientRect();
          return b.top >= resultsBox.top && b.bottom <= resultsBox.bottom + 1;
        }).length
      : 0;
    const mainWidth = Math.round(document.querySelector("#main")?.getBoundingClientRect().width || 0);
    const lens = document.querySelector("#lens");
    const lensOpen = lens && !lens.hidden;
    const lensControls = lensOpen ? lens.querySelectorAll("button, input").length : 0;
    const advancedControlsInSearch = lensOpen
      ? lens.querySelectorAll('[data-act="set-mode"], [data-act="toggle-clause"]').length
      : 0;
    const lensBody = document.querySelector("#lensBody");
    const lensScrollable = lensOpen && lensBody ? lensBody.scrollHeight > lensBody.clientHeight + 2 : false;
    const ledgerRows = lensOpen ? [...lens.querySelectorAll(".ledger-row")] : [];
    const visibleClausesNoScroll =
      lensOpen && lensBody
        ? ledgerRows.filter((r) => r.getBoundingClientRect().bottom <= lensBody.getBoundingClientRect().bottom + 2).length
        : 0;
    const dlg = document.querySelector("#tagEditorDialog");
    const editControls = dlg?.open ? dlg.querySelectorAll("button, input, summary").length : 0;
    const summaryEl = document.querySelector("#summary");
    const conditionHeight = summaryEl && !summaryEl.hidden ? Math.round(summaryEl.getBoundingClientRect().height) : 0;
    const hOverflow = document.documentElement.scrollWidth > document.documentElement.clientWidth + 1;

    return {
      firstRowTop,
      mainWidth,
      fullRows,
      lensControls,
      advancedControlsInSearch,
      visibleClausesNoScroll,
      lensScrollable,
      editControls,
      conditionHeight,
      hOverflow,
    };
  });
}

async function run() {
  const browser = await chromium.launch();
  const metrics = {};

  try {
    // Desktop 1280x900
    const dCtx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    await dCtx.route("https://fonts.**/*", (route) => route.abort());
    const dPage = await dCtx.newPage();
    await dPage.goto(`${baseUrl}?capture=1`, { waitUntil: "domcontentloaded" });

    for (const scn of SCENARIOS) {
      await dPage.evaluate((s) => window.FKP.scenario(s), scn);
      await dPage.waitForTimeout(50);
      if (scn === "detail-tech") {
        await dPage.evaluate(() => {
          const dt = document.querySelector("#detailTech");
          if (dt) dt.scrollIntoView({ block: "end" });
        });
      }
      metrics[`desktop/${scn}`] = await measureState(dPage);
      await dPage.screenshot({ path: path.join(shotsDir, `desktop-${scn}.png`) });
    }

    // Dark theme shot
    await dPage.evaluate(() => {
      document.documentElement.dataset.theme = "dark";
      window.FKP.scenario("edit-single");
    });
    await dPage.waitForTimeout(50);
    await dPage.screenshot({ path: path.join(shotsDir, "desktop-dark-edit-single.png") });
    await dPage.evaluate(() => {
      document.documentElement.dataset.theme = "light";
    });

    // 200% text enlargement shot
    await dPage.evaluate(() => {
      document.documentElement.style.fontSize = "200%";
      window.FKP.scenario("search-3and");
    });
    await dPage.waitForTimeout(50);
    metrics["desktop/text200-search-3and"] = await measureState(dPage);
    await dPage.screenshot({ path: path.join(shotsDir, "text200-search-3and.png") });
    await dCtx.close();

    // Narrow Touch 412x915
    const nCtx = await browser.newContext({ viewport: { width: 412, height: 915 }, hasTouch: true, isMobile: true });
    await nCtx.route("https://fonts.**/*", (route) => route.abort());
    const nPage = await nCtx.newPage();
    await nPage.goto(`${baseUrl}?capture=1&input=touch`, { waitUntil: "domcontentloaded" });

    for (const scn of SCENARIOS) {
      await nPage.evaluate((s) => window.FKP.scenario(s), scn);
      await nPage.waitForTimeout(50);
      metrics[`narrow/${scn}`] = await measureState(nPage);
      await nPage.screenshot({ path: path.join(shotsDir, `narrow-${scn}.png`) });
    }

    // Soft-keyboard open height (412x510)
    await nPage.setViewportSize({ width: 412, height: 510 });
    await nPage.evaluate(() => window.FKP.scenario("edit-single"));
    await nPage.waitForTimeout(50);
    metrics["narrow/keyboard-412x510"] = await measureState(nPage);
    await nPage.screenshot({ path: path.join(shotsDir, "narrow-keyboard-edit.png") });

    // 200% Zoom (640x450)
    await nPage.setViewportSize({ width: 640, height: 450 });
    await nPage.evaluate(() => window.FKP.scenario("edit-conflict"));
    await nPage.waitForTimeout(50);
    metrics["zoom200/edit-conflict"] = await measureState(nPage);
    await nPage.screenshot({ path: path.join(shotsDir, "zoom200-edit-conflict.png") });

    await nCtx.close();
  } finally {
    await browser.close();
  }

  fs.writeFileSync(path.join(dir, "metrics.json"), JSON.stringify(metrics, null, 2));
  console.log(`Captured screenshots in ${shotsDir} and wrote metrics.json`);
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});

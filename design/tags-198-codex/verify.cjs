"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright");

const root = __dirname;
const output = path.join(root, "screenshots");
const pageUrl = pathToFileURL(path.join(root, "index.html")).href;

fs.mkdirSync(output, { recursive: true });

async function ready(page) {
  await page.goto(pageUrl, { waitUntil: "networkidle" });
  await page.waitForSelector("#rows [data-id]");
  await expectNoPageErrors(page);
}

function expectNoPageErrors(page) {
  const errors = page.__errors || [];
  assert.deepEqual(errors, [], "the prototype emitted a page error");
}

async function choose(page, key) {
  const value = key.slice(key.indexOf(":") + 1);
  await page.locator("#query").fill(value);
  const available = await page.locator("#choices button[data-key]").evaluateAll(buttons => buttons.map(button => button.dataset.key));
  assert.ok(available.includes(key), `missing ${key}; choices: ${available.join(", ")}`);
  const choice = page.locator(`#choices button[data-key="${key.toLowerCase()}"]`);
  await choice.waitFor();
  await choice.click();
}

async function shot(page, name) {
  await page.screenshot({ path: path.join(output, name + ".png"), fullPage: true });
}

async function desktopStates(browser) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, locale: "ja-JP", colorScheme: "light" });
  const page = await context.newPage();
  page.setDefaultTimeout(3_000);
  page.__errors = [];
  page.on("pageerror", error => page.__errors.push(error.message));

  await ready(page);
  await page.locator("#query").fill("Aoba");
  await shot(page, "desktop-normal-search");
  assert.match(await page.locator("#count").textContent(), /3 曲/);

  await ready(page);
  await page.locator("#query").fill("2015");
  await shot(page, "desktop-year-or-name");
  assert.equal(await page.locator('#choices button[data-key="year:2015"]').count(), 1);
  assert.equal(await page.locator('#choices button[data-key="tag:2015"]').count(), 1);

  await ready(page);
  await choose(page, "year:2015");
  await choose(page, "tag:日本人トラックメーカー");
  await choose(page, "tag:アニソンremix");
  await shot(page, "desktop-three-and");
  assert.match(await page.locator("#summary").textContent(), /制作年 2015/);
  assert.equal(await page.locator("#count").textContent(), "5 曲");

  await ready(page);
  for (const key of ["year:2015", "tag:pop", "tag:dawn", "tag:live edit", "tag:square-wave bass", "tag:vocal cut", "tag:2015", "tag:festival recording", "tag:rare press"]) await choose(page, key);
  await page.locator("#conditions").click();
  await shot(page, "desktop-nine-conditions");
  assert.equal(await page.locator("#ruleList button").count(), 9);
  await page.locator('input[name="mode"][value="any"]').check();
  await page.locator("#done").click();
  assert.match(await page.locator("#summary").textContent(), /または/);

  await ready(page);
  await page.locator('#rows [data-id="0"]').click();
  await shot(page, "desktop-detail");
  assert.equal(await page.locator("#detail").isVisible(), true);
  await page.locator("#edit").click();
  assert.equal(await page.locator("#editor").evaluate(dialog => dialog.open), true);
  assert.match(await page.locator("#editor-body").textContent(), /Pop/);
  await page.locator("#editor-add").fill("Archive pick");
  await page.locator("#editor-add-button").click();
  assert.match(await page.locator("#editor-body").textContent(), /Archive pick/);
  await shot(page, "desktop-single-editor");
  await page.locator("#editor-cancel").click();
  assert.equal(await page.locator("#edit").evaluate(element => document.activeElement === element), true);

  await ready(page);
  await page.locator('#rows [data-id="4"]').click();
  await page.locator("#edit").click();
  await page.locator("#editor-add").fill("Archive signal 11");
  await shot(page, "desktop-many-tags");
  assert.match(await page.locator("#editor-body").textContent(), /Archive signal 110/);
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.locator("#selectRows").click();
  await page.locator('[data-pick="0"]').check();
  await page.locator('[data-pick="2"]').check();
  await page.locator("#bulk").click();
  await shot(page, "desktop-bulk-editor");
  assert.match(await page.locator("#editor-summary").textContent(), /表示中に選択した/);
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.locator('#rows [data-id="0"]').click();
  await page.locator("#edit").click();
  await page.locator("#editor-add").fill("Conflict proof");
  await page.locator("#editor-add-button").click();
  await page.locator("#editor-experiments summary").click();
  await page.locator('[data-fault="stale"]').click();
  await page.locator("#editor-experiments summary").click();
  await page.locator("#editor-save").click();
  await shot(page, "desktop-save-conflict");
  assert.match(await page.locator("#editor-status").textContent(), /別の編集が先に保存/);
  assert.equal(await page.locator("#editor-reload").isVisible(), true);

  await ready(page);
  await page.locator("#conditions").click();
  await page.locator("#unset").check();
  await page.locator("#done").click();
  assert.match(await page.locator("#count").textContent(), /曲/);
  const ids = await page.locator("#rows [data-id]").evaluateAll(buttons => buttons.map(button => button.dataset.id));
  assert.equal(ids.includes("5"), false, "pending automatic metadata is not shown as an unset year");
  assert.equal(ids.includes("6"), true, "manual unset remains searchable while metadata is pending");

  await ready(page);
  await page.addStyleTag({ content: "html { font-size: 200%; }" });
  await shot(page, "desktop-text-200");
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
  assert.equal(overflow, false, "200 percent text introduces horizontal overflow");
  expectNoPageErrors(page);
  await context.close();
}

async function touchStates(browser) {
  const context = await browser.newContext({ viewport: { width: 412, height: 915 }, hasTouch: true, isMobile: true, locale: "ja-JP", colorScheme: "light" });
  const page = await context.newPage();
  page.setDefaultTimeout(3_000);
  page.__errors = [];
  page.on("pageerror", error => page.__errors.push(error.message));

  await ready(page);
  await page.locator("#query").fill("Aoba");
  await shot(page, "touch-normal-search");
  assert.match(await page.locator("#count").textContent(), /3 曲/);

  await ready(page);
  await page.locator("#query").fill("2015");
  await shot(page, "touch-year-or-name");
  assert.equal(await page.locator("#choices").isVisible(), true);
  assert.equal(await page.locator('#choices button[data-key="year:2015"]').count(), 1);
  assert.equal(await page.locator('#choices button[data-key="tag:2015"]').count(), 1);

  await ready(page);
  await choose(page, "year:2015");
  await choose(page, "tag:日本人トラックメーカー");
  await choose(page, "tag:アニソンremix");
  await shot(page, "touch-three-and");
  assert.equal(await page.locator("#count").textContent(), "5 曲");

  await ready(page);
  for (const key of ["year:2015", "tag:pop", "tag:dawn", "tag:live edit", "tag:square-wave bass", "tag:vocal cut", "tag:2015", "tag:festival recording", "tag:rare press"]) await choose(page, key);
  await page.locator("#conditions").click();
  await shot(page, "touch-nine-conditions");
  assert.equal(await page.locator("#ruleList button").count(), 9);
  await page.locator("#done").click();

  await ready(page);
  await page.locator('#rows [data-id="0"]').click();
  await shot(page, "touch-detail");
  await page.locator("#edit").click();
  assert.equal(await page.locator("#editor").evaluate(dialog => dialog.open), true);
  await page.locator("#editor-add").fill("Archive pick");
  await page.locator("#editor-add-button").click();
  await shot(page, "touch-single-editor");
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.locator('#rows [data-id="4"]').click();
  await page.locator("#edit").click();
  await page.locator("#editor-add").fill("Archive signal 11");
  await shot(page, "touch-many-tags");
  assert.match(await page.locator("#editor-body").textContent(), /Archive signal 110/);
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.locator("#selectRows").click();
  await page.locator('[data-pick="0"]').check();
  await page.locator('[data-pick="2"]').check();
  await page.locator("#bulk").click();
  await shot(page, "touch-bulk-editor");
  assert.match(await page.locator("#editor-summary").textContent(), /表示中に選択した/);
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.locator('#rows [data-id="0"]').click();
  await page.locator("#edit").click();
  await page.locator("#editor-add").fill("Conflict proof");
  await page.locator("#editor-add-button").click();
  await page.locator("#editor-experiments summary").click();
  await page.locator('[data-fault="stale"]').click();
  await page.locator("#editor-experiments summary").click();
  await page.locator("#editor-save").click();
  await shot(page, "touch-save-conflict");
  assert.equal(await page.locator("#editor-reload").isVisible(), true);
  await page.locator("#editor-cancel").click();

  await ready(page);
  await page.setViewportSize({ width: 412, height: 540 });
  await page.locator("#query").fill("Aoba");
  await shot(page, "touch-short-viewport-search");
  assert.equal(await page.locator("#query").evaluate(element => document.activeElement === element), true);
  expectNoPageErrors(page);
  await context.close();
}

(async () => {
  const browser = await chromium.launch({
    channel: process.env.PLAYWRIGHT_CHANNEL || "msedge",
    executablePath: process.env.PLAYWRIGHT_EXECUTABLE,
    headless: true,
  });
  try {
    await desktopStates(browser);
    await touchStates(browser);
    console.log(JSON.stringify({ ok: true, screenshots: fs.readdirSync(output).filter(name => name.endsWith(".png")).sort() }, null, 2));
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error.stack || error);
  process.exitCode = 1;
});

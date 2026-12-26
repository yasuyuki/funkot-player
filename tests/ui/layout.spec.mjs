import { readFile } from "node:fs/promises";
import { test, expect } from "@playwright/test";
import { openView } from "./nav.mjs";

async function controlIssues(page, scope = "body") {
  return page.locator(scope).evaluate(root => {
    const css = getComputedStyle(document.documentElement);
    const coarse = matchMedia("(pointer: coarse)").matches;
    const font = parseFloat(css.fontSize) * parseFloat(css.getPropertyValue(coarse ? "--font-size-md" : "--font-size-sm"));
    const target = coarse ? 44 : 28;
    return [...root.querySelectorAll('button, input:not([type="checkbox"]):not([type="radio"]), select')]
      .filter(el => el.getClientRects().length && getComputedStyle(el).visibility !== "hidden")
      .flatMap(el => {
        const s = getComputedStyle(el), b = el.getBoundingClientRect();
        const failures = [];
        const row = el.matches(".row-select");
        if (Math.abs(parseFloat(s.fontSize) - font) > 0.01) failures.push(`font=${s.fontSize}`);
        if (!row && Math.abs(parseFloat(s.lineHeight) - font * 1.5) > 0.01) failures.push(`line=${s.lineHeight}`);
        if (b.height < target || b.width < target) failures.push(`target=${b.width}x${b.height}`);
        return failures.length ? [{ control: el.getAttribute("aria-label") || el.textContent.trim(), failures }] : [];
      });
  });
}

async function capture(page, testInfo, name) {
  await page.mouse.move(0, 0);
  const path = testInfo.outputPath(`${name}.jpg`);
  await page.screenshot({ path, quality: 75, animations: "disabled", caret: "hide" });
  await testInfo.attach(name, { path, contentType: "image/jpeg" });
}

test("shared controls, dense browsing, history and playback retain readable targets", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = Array.from({ length: 24 }, (_, i) => ({ ...store.libraryList[i % 6], path: `/fixture/music/dense-${i}.mp3`, content_hash: String(i).padStart(64, "0") }));
    store.library = new Map(rows.map(row => [row.path, row]));
    window.__uiFixture.setReply("refresh_library", { rows, persistence_error: null });
    store.playHistory = { log: [], log_total: 0, tracks: rows.map((row, i) => ({ ...row, track_hash: row.content_hash, count: i + 1, last_played_ms: 1767225600000, missing: false })) };
    window.__uiFixture.setReply("list_play_history", store.playHistory);
    store.player = { ...store.player, phase: "playing", now_playing: rows[1].path, playback_started_frames: 48000, duration_secs: 257, position_secs: 60, last_transition: { from: rows[0].path, to: rows[1].path, seconds_ago: 42 } };
    window.__uiFixture.setReply("player_state", store.player);
  });
  await expect(page.locator("section.library li.row")).toHaveCount(24);
  expect(await controlIssues(page)).toEqual([]);
  const narrow = testInfo.project.name === "narrow";
  expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(narrow);
  expect((await page.locator("section.library .add").first().boundingBox()).height).toBe(narrow ? 44 : 28);
  await capture(page, testInfo, "dense-library");
  const add = page.locator("section.library .add").first();
  await add.evaluate(el => el.style.fontSize = "30px");
  expect((await controlIssues(page)).some(issue => issue.failures.includes("font=30px"))).toBe(true);
  await add.evaluate(el => el.style.removeProperty("font-size"));

  await openView(page, "history");
  await expect(page.locator("section.history li.row")).toHaveCount(24);
  expect(await controlIssues(page)).toEqual([]);
  await capture(page, testInfo, "dense-history");
  await page.locator("section.history li.row").last().scrollIntoViewIfNeeded();
  await expect(page.locator(".playback-bar")).toBeInViewport();
  for (const button of await page.locator(".playback-bar button").all()) {
    await expect(button).toBeInViewport({ ratio: 1 });
    await button.click({ trial: true });
  }
  expect(await controlIssues(page, ".playback-bar")).toEqual([]);
  await expect(page.locator(".playback-bar .title")).toHaveCSS("user-select", "none");
  await expect(page.locator("#last-transition-pair")).toHaveCSS("user-select", "none");
  await capture(page, testInfo, "playing-bar");
  const playing = page.locator(".playback-bar button.now");
  const title = await playing.locator(".title").innerText();
  const resting = await playing.evaluate(button => getComputedStyle(button).backgroundColor);
  if (narrow) await playing.tap();
  else await playing.click();
  await expect(page.locator("#track-detail-title")).toHaveText(title);
  if (narrow) {
    await page.evaluate(() => window.dispatchEvent(new Event("funkot-back", { cancelable: true })));
    await expect(playing).toHaveCSS("background-color", resting);
  } else await page.locator(".track-panel .back").click();
  await expect(page.locator("section.history")).toBeVisible();
  await expect(playing).toBeFocused();
  await page.evaluate(() => document.documentElement.style.fontSize = "200%");
  expect(await controlIssues(page, ".playback-bar")).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await capture(page, testInfo, "text-enlarged");
  await page.evaluate(() => document.documentElement.style.removeProperty("font-size"));

  await openView(page, "queue");
  const queue = page.locator("section.queue");
  await expect(queue).toBeVisible();
  const footer = queue.locator(".edit-footer");
  await queue.getByRole("button", { name: "Select Pulse", exact: true }).first().click();
  await expect(footer).toBeInViewport({ ratio: 1 });
  const footerBox = await footer.boundingBox(), barBox = await page.locator(".playback-bar").boundingBox();
  expect(footerBox.y + footerBox.height).toBeLessThanOrEqual(barBox.y);
  expect(await controlIssues(page, "section.queue .edit-footer")).toEqual([]);
  await capture(page, testInfo, "queue-footer");
});

test("assistive technology reads the playback state, track, source and time", async ({ page }) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6);
  const bar = page.getByRole("toolbar", { name: "Playback controls" });
  for (const [phase, paused, state] of [["playing", false, "Playing"], ["paused", true, "Paused"]]) {
    await page.evaluate(async ({ phase, paused }) => {
      const { store } = await import("/src/lib/state.svelte.ts");
      store.player = { ...store.player, phase, paused, now_playing: "/fixture/music/track-1.mp3", playback_started_frames: 48000, duration_secs: 257, position_secs: 60 };
      window.__uiFixture.setReply("player_state", store.player);
    }, { phase, paused });
    // The time stays out of the button's name: a focused button whose name changes every second is read again and again.
    await expect(bar.getByRole("button", { name: `Track details: ${state}, Pulse, DJ Example`, exact: true })).toBeVisible();
    // A button's own content is not exposed separately, so the rest has to sit beside it.
    await expect(bar).toMatchAriaSnapshot(`
      - toolbar "Playback controls":
        - button /^Track details/
        - text: /Night set with an intentionally very long name.* 1:\\d\\d \\/ 4:17/
    `);
  }
});

test("ja/en/id browsing and tag controls stay reachable with a short viewport", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6);
  for (const locale of ["ja", "en", "id"]) {
    await page.evaluate(async locale => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale(locale), locale);
    expect(await controlIssues(page)).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await capture(page, testInfo, `browse-${locale}`);
  }
  await page.evaluate(async () => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale("en"));
  const library = page.locator("section.library");
  await library.getByRole("combobox", { name: "Search by year, tag or text" }).fill("funkot");
  await page.keyboard.press("Enter");
  await library.getByRole("button", { name: /^Conditions 1/ }).click();
  expect(await controlIssues(page, "section.library")).toEqual([]);
  await capture(page, testInfo, "tag-filter-controls");
  await library.getByRole("button", { name: "Remove every condition", exact: true }).click();
  await library.getByRole("button", { name: "Select several tracks" }).click();
  await library.getByLabel("Select Pulse", { exact: true }).check();
  await library.getByRole("button", { name: "Edit visible selected (1)" }).click();
  const dialog = page.locator("aside.track-panel");
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("heading", { name: "Edit tags: Pulse", exact: true })).toBeVisible();
  await capture(page, testInfo, "tag-editor-selected-single");
  expect(await controlIssues(page, "aside.track-panel")).toEqual([]);
  await page.setViewportSize({ width: testInfo.project.use.viewport.width, height: 400 });
  const value = dialog.getByRole("combobox", { name: "Find or create a tag" });
  await value.fill("Keep this draft after failure");
  await page.keyboard.press("Enter");
  const pending = dialog.getByRole("region", { name: "Changes to save" }).getByText("+ Keep this draft after failure", { exact: true });
  await expect(pending).toBeVisible();
  await value.scrollIntoViewIfNeeded();
  await expect(value).toBeInViewport({ ratio: 1 });
  await value.click({ trial: true });
  await page.evaluate(() => {
    window.__uiFixture.setReply("update_track_tags", null);
    window.__uiFixture.failNext("update_track_tags", { code: "persist_failed", message: "synthetic failure" });
  });
  const save = dialog.getByRole("button", { name: "Save 1 change", exact: true });
  await save.scrollIntoViewIfNeeded();
  await expect(save).toBeInViewport({ ratio: 1 });
  await save.click();
  await expect(pending).toBeVisible();
  await expect(dialog.getByRole("alert")).toContainText("save again");
  await expect(save).toBeInViewport({ ratio: 1 });
  await value.scrollIntoViewIfNeeded();
  await expect(value).toBeInViewport({ ratio: 1 });
  await value.click({ trial: true });
  const payload = await page.evaluate(() => window.__uiFixture.calls.find(call => call.command === "update_track_tags").args.request);
  expect(payload.targets).toEqual([{ path: "/fixture/music/track-1.mp3", expected_hash: "1".repeat(64) }]);
  expect(payload.patch.add).toContainEqual("Keep this draft after failure");
  await capture(page, testInfo, "tag-failed-short-viewport");
  await value.focus();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(library.getByRole("button", { name: "Edit visible selected (1)" })).toBeFocused();
  // Cancelling keeps the draft one step away, next to the place it was opened from.
  await library.getByRole("button", { name: "Back to the draft", exact: true }).click();
  await expect(pending).toBeVisible();
});

test("two-column boundary and overflow menu preserve controls and focus", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "desktop", "One representative two-column boundary");
  await page.setViewportSize({ width: 1024, height: 900 });
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6);
  const columns = await page.locator(".panes").evaluate(el => getComputedStyle(el).gridTemplateColumns.split(" "));
  expect(columns).toHaveLength(2);
  expect(await controlIssues(page)).toEqual([]);
  await capture(page, testInfo, "browse-1024");
  const menu = page.getByRole("button", { name: "menu", exact: true });
  await menu.click();
  expect(await controlIssues(page, ".overflow")).toEqual([]);
  await page.locator(".overflow .menu button").last().scrollIntoViewIfNeeded();
  await page.locator(".overflow .menu button").last().click({ trial: true });
  await capture(page, testInfo, "menu-1024");
  await page.keyboard.press("Escape");
  await expect(menu).toBeFocused();
});

test("the menu ends with the app version and the licenses, readable at 200% text", async ({ page }, testInfo) => {
  const { version } = JSON.parse(await readFile(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  await page.goto("/tests/ui/");
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.localeReady)).toBe(true);
  await page.getByRole("button", { name: "menu", exact: true }).click();
  const last = page.locator(".overflow .menu > *").last();
  const shown = page.locator(".overflow .menu .version");
  for (const [locale, label, licenses] of [["en", "Version", "Open source licenses"], ["id", "Versi", "Lisensi sumber terbuka"], ["ja", "バージョン", "オープンソースライセンス"]]) {
    await page.evaluate(async locale => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale(locale), locale);
    await expect(shown).toHaveText(`${label} ${version}`);
    await expect(last).toHaveText(licenses);
  }
  await last.scrollIntoViewIfNeeded();
  await capture(page, testInfo, "menu-version");
  await page.evaluate(() => {
    document.documentElement.style.fontSize = "200%";
    document.body.style.fontSize = "1rem";
  });
  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport({ ratio: 1 });
  await capture(page, testInfo, "menu-version-200");
});

test("the menu ends inside the screen when only the text is enlarged", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.localeReady)).toBe(true);
  await page.evaluate(async () => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale("ja"));
  await page.getByRole("button", { name: "menu", exact: true }).click();
  // Android's font size doubles the text and leaves rem, and so every rem length, alone.
  await page.evaluate(() => {
    const sizes = [...document.querySelectorAll("header.top, header.top *")].map(el => [el, parseFloat(getComputedStyle(el).fontSize)]);
    for (const [el, size] of sizes) el.style.fontSize = `${size * 2}px`;
  });
  const menu = page.locator(".overflow .menu");
  const last = menu.locator(":scope > *").last();
  await expect.poll(() => menu.evaluate(el => innerHeight - el.getBoundingClientRect().bottom)).toBeGreaterThanOrEqual(0);
  await menu.evaluate(el => el.scrollTo(0, el.scrollHeight));
  await expect(last).toBeInViewport({ ratio: 1 });
  await capture(page, testInfo, "menu-large-text");
});

test("open source licenses list every package and show its full text", async ({ page }, testInfo) => {
  const { packages, texts } = JSON.parse(await readFile(new URL("../../src/lib/open-source-licenses.json", import.meta.url), "utf8"));
  await page.goto("/tests/ui/");
  await openView(page, "licenses");
  await expect(page.getByRole("heading", { name: "Open source licenses" })).toBeVisible();
  const rows = page.locator(".licenses details");
  await expect(rows).toHaveCount(packages.length);
  await capture(page, testInfo, "licenses");
  const index = packages.findIndex(entry => entry.name === "symphonia");
  const row = rows.nth(index);
  await row.locator("summary").focus();
  await page.keyboard.press("Enter");
  await expect(row.locator("pre")).toHaveText(packages[index].texts.map(text => texts[text]), { useInnerText: false });
  await expect(row).toContainText(packages[index].source);
  await row.locator("summary").evaluate(element => element.scrollIntoView());
  await capture(page, testInfo, "licenses-open");
  expect(await page.locator(".main").evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true);
  await page.evaluate(() => {
    document.documentElement.style.fontSize = "200%";
    document.body.style.fontSize = "1rem";
  });
  expect(await page.locator(".main").evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true);
  await row.locator("summary").evaluate(element => element.scrollIntoView());
  await capture(page, testInfo, "licenses-200");
  await page.evaluate(() => window.dispatchEvent(new Event("funkot-back", { cancelable: true })));
  await expect(page.locator("section.library")).toBeVisible();
});

test("reset analysis confirms exit and sends only the confirmed request", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await page.getByRole("button", { name: "menu", exact: true }).click();
  const reset = page.getByRole("button", { name: "Reset analysis results" });
  await reset.scrollIntoViewIfNeeded();
  await capture(page, testInfo, "reset-analysis");
  const count = () => page.evaluate(() => window.__uiFixture.calls.filter(c => c.command === "reset_analysis").length);
  page.once("dialog", dialog => dialog.dismiss());
  await reset.click();
  expect(await count()).toBe(0);
  page.once("dialog", dialog => dialog.accept());
  await reset.click();
  await expect.poll(count).toBe(1);
  await expect(reset).toBeHidden();
});

test("admission toggle reports a failed save and keeps the visible setting", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  const menu = page.getByRole("button", { name: "menu", exact: true });
  await menu.click();
  const off = page.getByRole("button", { name: "Play non-Funkot too: OFF", exact: true });
  await expect(off).toBeVisible();
  await page.evaluate(() => window.__uiFixture.failNext("set_allow_non_funkot", "synthetic save failure"));
  await off.click();
  await expect(page.getByRole("status")).toContainText("synthetic save failure");
  const calls = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_allow_non_funkot"));
  expect(calls).toHaveLength(1);
  expect(calls[0].args).toEqual({ allow: true });
  await menu.click();
  await expect(page.getByRole("button", { name: "Play non-Funkot too: OFF", exact: true })).toBeVisible();
  await capture(page, testInfo, "admission-save-failed");
});

test("editor controls preserve shared geometry with translated and enlarged labels", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6);
  await openView(page, "all");
  expect(await controlIssues(page, ".wrap")).toEqual([]);
  await openView(page, "flags");
  await page.locator(".list .row").filter({ hasText: "Pulse" }).getByRole("button").first().click();
  await page.getByRole("combobox").selectOption("partner-missing");
  await expect(page.locator(".selected-partner button")).toBeDisabled();
  await page.getByRole("combobox").selectOption("partner-long");
  for (const locale of ["ja", "id"]) {
    await page.evaluate(async locale => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale(locale), locale);
    expect(await controlIssues(page)).toEqual([]);
    await capture(page, testInfo, `flagged-${locale}`);
  }
  await page.evaluate(() => document.documentElement.style.fontSize = "200%");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(await controlIssues(page)).toEqual([]);
  await page.locator(".chip-editor button").first().click({ trial: true });
  await page.locator(".actions button").last().click({ trial: true });
  await capture(page, testInfo, "flagged-enlarged");
});

test("the WebView's own context menu is suppressed except in text fields", async ({ page }) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library")).toBeAttached();
  const prevented = (selector) => page.evaluate((selector) => {
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    document.querySelector(selector).dispatchEvent(event);
    return event.defaultPrevented;
  }, selector);
  expect(await prevented("body")).toBe(true);
  expect(await prevented(".top")).toBe(true);
  expect(await prevented("section.library input[type=search], section.library input:not([type=checkbox])")).toBe(false);
  await page.locator("section.library li.row").first().click({ button: "right" });
  await expect(page.getByRole("menu")).toBeVisible();
});

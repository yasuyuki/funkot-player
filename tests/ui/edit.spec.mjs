import { test, expect } from "@playwright/test";
import { writeFile } from "node:fs/promises";
import { openView } from "./nav.mjs";

async function openEdit(page) {
  await page.goto("/tests/ui/");
  await expect(page.locator(".library li.row")).toHaveCount(6, { timeout: 15000 });
  await openView(page, "flags");
}

function allTracksTarget(page, project, title) {
  const all = page.locator(".wrap");
  return project === "narrow"
    ? all.locator(".card").filter({ hasText: title })
    : all.locator("tbody tr").filter({ hasText: title });
}

test("rejected label write shows the durable library snapshot without Undo", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  await page.clock.install();
  const setup = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const before = store.libraryList.map((row, index) => index === 0
      ? { ...row, label: true, is_funkot: true }
      : row);
    const durable = before.map((row, index) => index === 0
      ? { ...row, label: false, is_funkot: true }
      : row);
    store.library = new Map(before.map(row => [row.path, row]));

    const refreshes = window.__uiFixture.calls.filter(call => call.command === "refresh_library").length;
    window.__uiFixture.delayNext("refresh_library");
    window.__uiFixture.failNext("set_label", "synthetic label rejection");
    return { durable, refreshes };
  });
  const target = allTracksTarget(page, testInfo.project.name, "Pulse");
  const label = testInfo.project.name === "narrow"
    ? target.getByRole("button", { name: "Edit track" })
    : target.locator(".label-btn");
  if (testInfo.project.name === "narrow") {
    await label.click();
    await target.locator(".card-editor button").first().click();
  } else {
    await label.click();
  }
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 1);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic label rejection");
  await expect(page.locator(".toast .message")).toHaveText("synthetic label rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("label-rejection-pending-viewport.png"), fullPage: false });
  await page.clock.fastForward(8000);
  await expect(page.locator(".toast")).toHaveCount(0);
  await page.evaluate((rows) => window.__uiFixture.resolve("refresh_library", { rows, persistence_error: null }), setup.durable);
  if (testInfo.project.name === "narrow") {
    await expect(target.locator(".card-values")).toContainText("Non-Funkot");
  } else {
    await expect(target.locator(".label-btn")).toHaveText("Non-Funkot");
  }
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toContain("synthetic label rejection");
  const write = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_label").at(-1).args);
  expect(write).toMatchObject({ path: "/fixture/music/track-1.mp3", verdict: false });
  expect(await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const row = store.trackForPath("/fixture/music/track-1.mp3");
    return { label: row?.label, isFunkot: row?.is_funkot };
  })).toEqual({ label: false, isFunkot: true });
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").at(-1).args)).toEqual({ kickAnalysis: false });
  await expect(page.locator(".toast")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("label-rejection-viewport.png"), fullPage: false });
});

test("rejected folder label clears Undo and shows the durable library snapshot", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  const setup = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const before = store.libraryList.map((row, index) => ({
      ...row, path: `/fixture/music/folder/track-${index + 1}.mp3`, label: true, is_funkot: true,
    }));
    const durable = before.map(row => ({ ...row, label: false, is_funkot: true }));
    store.library = new Map(before.map(row => [row.path, row]));

    const refreshes = window.__uiFixture.calls.filter(call => call.command === "refresh_library").length;
    window.__uiFixture.delayNext("refresh_library");
    window.__uiFixture.failNext("set_folder_label", "synthetic folder rejection");
    return { durable, refreshes };
  });
  const all = page.locator(".wrap");
  const folder = testInfo.project.name === "narrow"
    ? all.locator("details[aria-label='Folder actions']")
    : all.locator(".folder-row").filter({ hasText: "folder" });
  if (testInfo.project.name === "narrow") await folder.locator("summary").click();
  await folder.getByRole("button", { name: "Non-Funkot" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 1);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic folder rejection");
  await expect(page.locator(".toast .message")).toHaveText("synthetic folder rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("folder-rejection-pending-viewport.png"), fullPage: false });
  await page.evaluate((rows) => window.__uiFixture.resolve("refresh_library", { rows, persistence_error: null }), setup.durable);
  const target = allTracksTarget(page, testInfo.project.name, "Pulse");
  if (testInfo.project.name === "narrow") {
    await expect(target.locator(".card-values")).toContainText("Non-Funkot");
  } else {
    await expect(target.locator(".label-btn")).toHaveText("Non-Funkot");
  }
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toContain("synthetic folder rejection");
  const write = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_folder_label").at(-1).args);
  expect(write).toMatchObject({ dir: "/fixture/music/folder", verdict: false });
  expect(await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    return store.libraryList.map(row => ({ label: row.label, isFunkot: row.is_funkot }));
  })).toEqual(Array.from({ length: 6 }, () => ({ label: false, isFunkot: true })));
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").at(-1).args)).toEqual({ kickAnalysis: false });
  expect(await page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.doUndoLastFolderLabel())).toBe(false);
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "undo_last_folder_label"))).toEqual([]);
  await expect(page.locator(".toast .message")).toHaveText("synthetic folder rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("folder-label-rejection-viewport.png"), fullPage: false });
});

test("rejected bars write shows the durable library snapshot without Undo", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  const setup = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = store.libraryList.map((row, index) => index === 1
      ? { ...row, intro_bars: 64, intro_manual: true }
      : row);
    const refreshes = window.__uiFixture.calls.filter(call => call.command === "refresh_library").length;
    window.__uiFixture.delayNext("refresh_library");
    window.__uiFixture.failNext("set_bars", "synthetic bars rejection");
    return { durable: rows, refreshes };
  });
  const target = allTracksTarget(page, testInfo.project.name, "Midnight on the coast");
  const opener = testInfo.project.name === "narrow"
    ? target.getByRole("button", { name: "Edit track" })
    : target.locator(".bars").first();
  await opener.click();
  const chips = page.locator(".chip-editor:visible").first();
  await chips.getByRole("button", { name: "64", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 1);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic bars rejection");
  await expect(page.locator(".toast .message")).toHaveText("synthetic bars rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("bars-rejection-pending-viewport.png"), fullPage: false });
  await page.evaluate((rows) => window.__uiFixture.resolve("refresh_library", { rows, persistence_error: null }), setup.durable);
  await expect(chips.getByRole("button", { name: "64*", exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toContain("synthetic bars rejection");
  const write = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").at(-1).args);
  expect(write).toMatchObject({ path: "/fixture/music/track-2.mp3", introBars: 64 });
  expect(await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const row = store.trackForPath("/fixture/music/track-2.mp3");
    return { introBars: row?.intro_bars, introManual: row?.intro_manual };
  })).toEqual({ introBars: 64, introManual: true });
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").at(-1).args)).toEqual({ kickAnalysis: false });
  await expect(page.locator(".toast .message")).toHaveText("synthetic bars rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("bars-rejection-viewport.png"), fullPage: false });
});

test("rejected label keeps its mutation error when reconciliation fails", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = store.libraryList.map((row, index) => index === 0
      ? { ...row, label: true, is_funkot: true }
      : row);
    store.library = new Map(rows.map(row => [row.path, row]));
    window.__uiFixture.failNext("set_label", "synthetic label rejection");
    window.__uiFixture.failNext("refresh_library", "synthetic refresh rejection");
  });
  const target = allTracksTarget(page, testInfo.project.name, "Pulse");
  if (testInfo.project.name === "narrow") {
    await target.getByRole("button", { name: "Edit track" }).click();
    await target.locator(".card-editor button").first().click();
  } else {
    await target.locator(".label-btn").click();
  }
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic label rejection");
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").at(-1).args)).toEqual({ kickAnalysis: false });
  await expect(page.locator(".toast .message")).toHaveText("synthetic label rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
});

test("rejected label reconciles after a busy refresh fails", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  const setup = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const before = store.libraryList.map((row, index) => index === 0
      ? { ...row, label: true, is_funkot: true }
      : row);
    const durable = before.map((row, index) => index === 0
      ? { ...row, label: false, is_funkot: true }
      : row);
    store.library = new Map(before.map(row => [row.path, row]));
    window.__uiFixture.setReply("refresh_library", { rows: durable, persistence_error: null });
    const refreshes = window.__uiFixture.calls.filter(call => call.command === "refresh_library").length;
    window.__uiFixture.delayNext("refresh_library");
    void store.doRefreshLibrary();
    window.__uiFixture.failNext("set_label", "synthetic label rejection");
    return { refreshes };
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 1);
  const target = allTracksTarget(page, testInfo.project.name, "Pulse");
  if (testInfo.project.name === "narrow") {
    await target.getByRole("button", { name: "Edit track" }).click();
    await target.locator(".card-editor button").first().click();
  } else {
    await target.locator(".label-btn").click();
  }
  await page.evaluate(() => window.__uiFixture.reject("refresh_library", "synthetic overlapping refresh failure"));
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 2);
  expect(await page.evaluate((refreshes) => window.__uiFixture.calls.filter(call => call.command === "refresh_library").slice(refreshes).map(call => call.args), setup.refreshes)).toEqual([
    { kickAnalysis: true },
    { kickAnalysis: false },
  ]);
  await expect.poll(() => page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const row = store.trackForPath("/fixture/music/track-1.mp3");
    return { label: row?.label, isFunkot: row?.is_funkot, error: store.lastError };
  })).toEqual({ label: false, isFunkot: true, error: "synthetic label rejection" });
  await expect(page.locator(".toast .message")).toHaveText("synthetic label rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
});

test("failed busy reconciliation is bounded and keeps its mutation error", async ({ page }) => {
  await openEdit(page);
  const setup = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = store.libraryList.map((row, index) => index === 0
      ? { ...row, label: true, is_funkot: true }
      : row);
    store.library = new Map(rows.map(row => [row.path, row]));
    const refreshes = window.__uiFixture.calls.filter(call => call.command === "refresh_library").length;
    window.__uiFixture.delayNext("refresh_library");
    void store.doRefreshLibrary();
    window.__uiFixture.failNext("set_label", "synthetic label rejection");
    return { refreshes };
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 1);
  expect(await page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.doSetLabel("/fixture/music/track-1.mp3", false))).toBeNull();
  await page.evaluate(() => {
    window.__uiFixture.failNext("refresh_library", "synthetic quiet refresh failure");
    window.__uiFixture.reject("refresh_library", "synthetic overlapping refresh failure");
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 2);
  expect(await page.evaluate((refreshes) => window.__uiFixture.calls.filter(call => call.command === "refresh_library").slice(refreshes).map(call => call.args), setup.refreshes)).toEqual([
    { kickAnalysis: true },
    { kickAnalysis: false },
  ]);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic label rejection");
  await expect(page.locator(".toast .message")).toHaveText("synthetic label rejection");
  await page.waitForTimeout(100);
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "refresh_library").length)).toBe(setup.refreshes + 2);
});

test("all-tracks retains its target, applies bars and Undo, and returns focus", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.getByRole("tab", { name: "All tracks" }).click();
  const all = page.locator(".wrap");
  const target = testInfo.project.name === "narrow"
    ? all.locator(".card").filter({ hasText: "Midnight on the coast" })
    : all.locator("tbody tr").filter({ hasText: "Midnight on the coast" });
  const opener = testInfo.project.name === "narrow"
    ? target.getByRole("button", { name: "Edit track" })
    : target.locator(".bars").first();
  await opener.click();
  const chips = all.locator(".chip-editor:visible").first();
  await chips.getByRole("button", { name: "48", exact: true }).click();
  await expect(chips.getByRole("button", { name: "48*", exact: true })).toBeVisible();
  const write = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").at(-1).args);
  expect(write).toMatchObject({ path: "/fixture/music/track-2.mp3", introBars: 48 });
  await page.locator(".toast button").click();
  await expect(chips.getByRole("button", { name: "32", exact: true })).toHaveClass(/current/);
  const undo = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").at(-1).args);
  expect(undo).toMatchObject({ path: "/fixture/music/track-2.mp3", introBars: 32, markManual: false });
  await page.evaluate(() => window.__uiFixture.failNext("set_bars", "synthetic persistence failure"));
  await chips.getByRole("button", { name: "64", exact: true }).click();
  await expect(chips.getByRole("button", { name: "32", exact: true })).toHaveClass(/current/);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toContain("synthetic");
  await page.screenshot({ path: testInfo.outputPath("all-tracks-edit-viewport.png"), fullPage: false });
  if (testInfo.project.name === "narrow") {
    await page.keyboard.press("Escape");
    await expect(opener).toBeFocused();
    await expect(target.locator(".card-editor")).toHaveCount(0);
    await expect(opener).toBeInViewport();
  }
});

test("all-tracks compares duplicate names and continues editing without losing the target", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = Array.from({ length: 24 }, (_, i) => ({ ...store.libraryList[i % 6],
      path: `/fixture/music/track-${i + 1}.mp3`, content_hash: String(i + 1).padStart(64, "0") }));
    store.library = new Map(rows.map(row => [row.path, row]));
    window.__uiFixture.setReply("refresh_library", { rows, persistence_error: null });
  });
  await page.getByRole("tab", { name: "All tracks", exact: true }).click();
  const narrow = testInfo.project.name === "narrow";
  const rows = page.locator(narrow ? ".cards .card" : ".table tbody tr:not(.folder-row):not(.chip-row)");
  await expect(rows).toHaveCount(24);
  const first = rows.filter({ has: page.locator(".path", { hasText: /^track-1\.mp3$/ }) });
  const duplicate = rows.filter({ has: page.locator(".path", { hasText: /^track-7\.mp3$/ }) });
  await expect(first.locator("strong")).toHaveText("Pulse");
  await expect(duplicate.locator("strong")).toHaveText("Pulse");
  const observations = [];
  for (const number of [7, 8]) {
    const row = rows.filter({ has: page.locator(".path", { hasText: new RegExp(`^track-${number}\\.mp3$`) }) });
    const opener = narrow ? row.getByRole("button", { name: "Edit track" }) : row.locator(".bars").first();
    const before = { scrollY: await page.evaluate(() => scrollY), opener: await opener.boundingBox() };
    await opener.click();
    const editingScrollY = await page.evaluate(() => scrollY);
    const chips = page.locator(".chip-editor:visible").first();
    await chips.getByRole("button", { name: "48", exact: true }).click();
    await chips.getByRole("button", { name: "64", exact: true }).click();
    await expect(chips.getByRole("button", { name: "64*", exact: true })).toHaveClass(/current/);
    const writes = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").slice(-2).map(call => call.args));
    expect(writes).toEqual([
      expect.objectContaining({ path: `/fixture/music/track-${number}.mp3`, introBars: 48 }),
      expect.objectContaining({ path: `/fixture/music/track-${number}.mp3`, introBars: 64 }),
    ]);
    await page.keyboard.press("Escape");
    await expect(page.locator(".chip-editor:visible")).toHaveCount(0);
    await expect(opener).toBeFocused();
    await expect(opener).toBeInViewport({ ratio: 1 });
    await expect(row).toContainText("64*");
    observations.push({ track: number, before, editingScrollY, returnedScrollY: await page.evaluate(() => scrollY), returnedOpener: await opener.boundingBox() });
  }
  await expect(first).not.toContainText("64*");
  const metricsPath = testInfo.outputPath("continued-edit-metrics.json");
  await writeFile(metricsPath, JSON.stringify(observations, null, 2) + "\n");
  await testInfo.attach("continued-edit-metrics", { path: metricsPath, contentType: "application/json" });
  await page.screenshot({ path: testInfo.outputPath("all-tracks-continued-edit.png"), fullPage: false });
  await page.evaluate(async () => {
    (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale("ja");
    document.documentElement.style.fontSize = "200%";
  });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  // Enlarged rows leave fewer mounted near the view: scroll from the top until this one is.
  const eighth = rows.filter({ has: page.locator(".path", { hasText: /^track-8\.mp3$/ }) });
  await page.locator(".main").evaluate(el => { el.scrollTop = 0; });
  await expect(async () => {
    if (await eighth.count() === 0) await page.locator(".main").evaluate(el => { el.scrollTop += el.clientHeight; });
    expect(await eighth.count()).toBe(1);
  }).toPass({ intervals: [50], timeout: 10000 });
  await eighth.scrollIntoViewIfNeeded();
  const clipped = await rows.locator("strong, .artist, .path").evaluateAll(elements =>
    elements.filter(el => el.scrollWidth > el.clientWidth + 1).map(el => el.textContent));
  expect(clipped).toEqual([]);
  const enlargedOpener = eighth.locator(narrow ? ".card-status button" : ".bars").first();
  await enlargedOpener.click();
  await page.locator(".chip-editor:visible button").first().click({ trial: true });
  await page.keyboard.press("Escape");
  await expect(enlargedOpener).toBeFocused();
  await expect(enlargedOpener).toBeInViewport({ ratio: 1 });
  await enlargedOpener.click({ trial: true });
  await page.screenshot({ path: testInfo.outputPath("all-tracks-enlarged.png"), fullPage: false });
});

test("rejected flagged bars write shows the durable bars without Undo", async ({ page }, testInfo) => {
  await openEdit(page);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = store.libraryList.map((row, index) => index === 0
      ? { ...row, outro_structure_bars: 64, outro_manual: true }
      : row);
    window.__uiFixture.setReply("refresh_library", { rows, persistence_error: null });
    window.__uiFixture.failNext("set_bars", "synthetic flagged bars rejection");
  });
  await page.locator(".list .row").filter({ hasText: "Pulse" }).getByRole("button").first().click();
  const chips = page.locator(".chip-editor:visible").first();
  await chips.getByRole("button", { name: "64", exact: true }).click();
  await expect(chips.getByRole("button", { name: "64*", exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.lastError)).toBe("synthetic flagged bars rejection");
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").at(-1).args)).toMatchObject({
    path: "/fixture/music/track-1.mp3", outroStructureBars: 64,
  });
  await expect(page.locator(".toast .message")).toHaveText("synthetic flagged bars rejection");
  await expect(page.locator(".toast .undo")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("flagged-bars-rejection-viewport.png"), fullPage: false });
});

test("flagged detail selects one partner and distinguishes back, cancel, and confirm", async ({ page }, testInfo) => {
  await openEdit(page);
  const row = page.locator(".list .row").filter({ hasText: "Pulse" });
  await row.getByRole("button").first().click();
  await expect(page.getByText("Outgoing · 3×")).toBeVisible();
  await page.getByRole("combobox", { name: "Transition partner" }).selectOption("partner-dawn");
  const listen = page.getByRole("button", { name: /Listen to the transition into “Dawn”/ });
  await listen.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "audition_transition").length)).toBe(1);
  await page.getByRole("button", { name: "48" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "set_bars").length)).toBe(1);
  await expect(page.getByRole("button", { name: "〔Cancel〕" })).toBeEnabled();
  await page.getByRole("button", { name: "〔Cancel〕" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "set_bars").length)).toBe(2);
  const cancelWrite = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "set_bars").at(-1).args);
  expect(cancelWrite).toMatchObject({ path: "/fixture/music/track-1.mp3", outroStructureBars: 32, markManual: false });

  await expect(page.locator(".flagged-list")).toBeVisible();
  await row.getByRole("button").first().click();
  await page.getByRole("button", { name: "48" }).click();
  await expect(page.getByRole("button", { name: "48*", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "← Back to list" }).click();
  await expect(page.locator(".flagged-list")).toBeVisible();
  await row.getByRole("button").first().click();
  await expect(page.getByRole("button", { name: "48*", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "〔Confirm〕" })).toBeEnabled();
  await page.getByRole("button", { name: "〔Confirm〕" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "dismiss_flags").length)).toBe(1);
  await expect(page.locator(".flagged-list")).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("flagged-list-viewport.png"), fullPage: false });
});

test("cancel without a local edit preserves a refreshed value", async ({ page }) => {
  await openEdit(page);
  await page.locator(".list .row").filter({ hasText: "Pulse" }).getByRole("button").first().click();
  await expect(page.getByRole("button", { name: "32", exact: true })).toHaveClass(/current/);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.flaggedRows = store.flaggedRows.map(row => row.path === "/fixture/music/track-1.mp3"
      ? { ...row, outro_structure_bars: 64, outro_manual: true } : row);
    window.__uiFixture.setReply("list_flagged_tracks", store.flaggedRows);
  });
  await expect(page.getByRole("button", { name: "64*", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "〔Cancel〕" }).click();
  await expect(page.locator(".flagged-list")).toBeVisible();
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars"))).toEqual([]);
});

test("track menu opens that track's intro/outro editor in All tracks", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect(page.locator(".library li.row")).toHaveCount(6, { timeout: 15000 });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const row = store.library.get("/fixture/music/track-5.mp3");
    store.library = new Map(store.library).set(row.path, { ...row, analyzed: false, intro_bars: null, outro_structure_bars: null });
  });
  await page.locator("section.library li.row").filter({ hasText: "帰り道のリミックス" }).click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Edit intro/outro" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);

  await page.locator("section.library li.row").filter({ hasText: "Last train" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit intro/outro" }).click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "All tracks", exact: true })).toHaveAttribute("aria-selected", "true");
  const target = allTracksTarget(page, testInfo.project.name, "Last train");
  const editor = testInfo.project.name === "narrow"
    ? target.locator(".card-editor")
    : page.locator(".wrap tr.chip-row");
  await expect(editor.locator(".chip-editor").first()).toBeInViewport();
  await expect(editor.getByRole("button", { name: "32", exact: true }).first()).toBeFocused();
  await editor.getByRole("button", { name: "48", exact: true }).first().click();
  const write = await page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "set_bars").at(-1).args);
  expect(write).toMatchObject({ path: "/fixture/music/track-6.mp3", introBars: 48 });
  await page.screenshot({ path: testInfo.outputPath("track-menu-bars-editor-viewport.png"), fullPage: false });
  if (testInfo.project.name === "narrow") {
    await page.keyboard.press("Escape");
    await expect(target.getByRole("button", { name: "Edit track" })).toBeFocused();
    await expect(target.locator(".card-editor")).toHaveCount(0);
  }
});

async function openManyTracks(page) {
  await page.goto("/tests/ui/");
  await expect(page.locator(".library li.row")).toHaveCount(6, { timeout: 15000 });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const rows = Array.from({ length: 1000 }, (_, i) => ({ ...store.libraryList[i % 6], title: `Track ${i}`,
      path: `/fixture/music/Folder ${Math.floor(i / 40)}/track-${i}.mp3`, content_hash: String(i).padStart(64, "0") }));
    store.library = new Map(rows.map(row => [row.path, row]));
    window.__uiFixture.setReply("refresh_library", { rows, persistence_error: null });
  });
}

test("all-tracks mounts only the rows near the view and keeps folders, columns and places", async ({ page }, testInfo) => {
  const narrow = testInfo.project.name === "narrow";
  await openManyTracks(page);
  await openView(page, "all");
  const main = page.locator(".main");
  const tracks = page.locator(".wrap [data-track-path]");
  const track = i => page.locator(`.wrap [data-track-path$="/track-${i}.mp3"]`);
  await expect(track(0)).toBeInViewport();
  expect(await tracks.count()).toBeLessThan(100);
  const columns = () => page.locator(".wrap th").evaluateAll(cells => cells.map(cell => cell.getBoundingClientRect().width));
  const widths = await columns();
  // Cards wrap to different heights: the end moves until the last ones are measured.
  const toEnd = () => expect(async () => {
    await main.evaluate(el => { el.scrollTop = el.scrollHeight; });
    await expect(track(999)).toBeInViewport({ timeout: 200 });
  }).toPass({ timeout: 5000 });
  if (narrow) await page.locator(".wrap summary").first().click();

  await main.evaluate(el => { el.scrollTop = el.scrollHeight / 2; });
  await expect(track(0)).toHaveCount(0);
  await expect.poll(() => tracks.count()).toBeGreaterThan(5);
  expect(await tracks.count()).toBeLessThan(100);
  expect(await columns()).toEqual(widths);
  // Every folder's header still stands before its own tracks.
  const order = await page.locator(narrow ? ".wrap .group-head, .wrap .card" : ".wrap tbody tr:not(.spacer)").evaluateAll(els =>
    els.map(el => el.dataset.trackPath?.match(/track-(\d+)/)[1] ?? el.textContent.match(/Folder (\d+)/)[0]));
  const whole = Array.from({ length: 1000 }, (_, i) => i % 40 === 0 ? [`Folder ${i / 40}`, String(i)] : [String(i)]).flat();
  const from = whole.indexOf(order[0]);
  expect(order).toEqual(whole.slice(from, from + order.length));

  await toEnd();
  if (narrow) {
    await expect(track(999)).toHaveAttribute("aria-posinset", "40");
    await expect(track(999)).toHaveAttribute("aria-setsize", "40");
  } else {
    // One header row, 25 folders and 1000 tracks.
    await expect(page.locator(".table")).toHaveAttribute("aria-rowcount", "1026");
    await expect(track(999)).toHaveAttribute("aria-rowindex", "1026");
  }

  await main.evaluate(el => { el.scrollTop = 0; });
  await expect(track(0)).toBeInViewport();
  if (narrow) await expect(page.locator(".wrap details").first()).toHaveAttribute("open", "");

  // Emptied while scrolled far down, then filled with a short list.
  await toEnd();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const all = store.library;
    store.library = new Map();
    await new Promise(resolve => setTimeout(resolve, 100));
    store.library = new Map([...all].slice(0, 6));
  });
  await expect(tracks).toHaveCount(6);
  await expect(track(0)).toBeInViewport();
});

test("the track menu's editor and its return reach a track far outside the mounted rows", async ({ page }, testInfo) => {
  const narrow = testInfo.project.name === "narrow";
  await openManyTracks(page);
  const main = page.locator(".main");
  const target = page.locator('.wrap [data-track-path$="/track-700.mp3"]');
  await page.evaluate(async () => (await import("/src/lib/ui.svelte.ts")).ui.openBarsEditor("/fixture/music/Folder 17/track-700.mp3"));
  const editor = narrow ? target.locator(".card-editor") : page.locator(".wrap tr.chip-row");
  await expect(editor.getByRole("button", { name: "32", exact: true }).first()).toBeFocused();
  // Rows measured after the jump must not push the editor out of view.
  await page.waitForTimeout(300);
  await expect(editor.getByRole("button", { name: "32", exact: true }).first()).toBeInViewport();
  await expect(target).toBeInViewport();

  // The open editor's row leaves the DOM; Escape still returns to its button.
  await main.evaluate(el => { el.scrollTop = 0; });
  await expect(target).toHaveCount(0);
  await page.keyboard.press("Escape");
  const opener = narrow ? target.getByRole("button", { name: "Edit track" }) : target.locator(".bars").first();
  await expect(opener).toBeFocused();
  await page.waitForTimeout(300);
  await expect(opener).toBeInViewport();
  await expect(page.locator(".wrap .chip-editor")).toHaveCount(0);
});

import { test, expect } from "@playwright/test";
import { writeFile } from "node:fs/promises";
import { openView } from "./nav.mjs";

async function dense(page) {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6, { timeout: 15000 });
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
}

function measure(page, rowSelector) {
  return page.evaluate((rowSelector) => {
    const bottom = document.querySelector(".playback-bar").getBoundingClientRect().top;
    const rows = [...document.querySelectorAll(rowSelector)].filter(e => e.getClientRects().length).map(e => e.getBoundingClientRect());
    const controls = [...document.querySelectorAll("button, select, input:not([type=checkbox])")]
      .filter(e => e.getClientRects().length).map(e => e.getBoundingClientRect()).filter(r => r.bottom > 0 && r.top < innerHeight);
    return {
      viewport: `${innerWidth}x${innerHeight}`,
      listTop: Math.round(rows[0].top),
      rowHeight: Math.round(rows[0].height),
      rowsFullyVisible: rows.filter(r => r.top >= 0 && r.bottom <= bottom).length,
      controlHeightMin: Math.min(...controls.map(r => Math.round(r.height))),
    };
  }, rowSelector);
}

const tab = (page, name) => page.getByRole("tab", { name, exact: true });

test("lists start near the top and controls match the input kind", async ({ page }, testInfo) => {
  const narrow = testInfo.project.name === "narrow";
  if (narrow) await page.addInitScript(() => Object.defineProperty(navigator, "userAgent", { value: "Android" }));
  await dense(page);
  const titleSize = narrow ? "16px" : "18.4px";
  await expect(page.locator("section.library .title").first()).toHaveCSS("font-size", titleSize);
  await page.mouse.move(0, 0);
  const out = { library: await measure(page, "section.library li.row") };
  await openView(page, "history");
  out.history = await measure(page, "section.history li.row");
  await openView(page, "queue");
  out.upNext = await measure(page, "section.queue li");
  await expect(page.locator("section.queue .title").first()).toHaveCSS("font-size", titleSize);
  expect(out.upNext.rowHeight).toBe(out.library.rowHeight);
  await openView(page, "all");
  out.allTracks = await measure(page, narrow ? ".wrap .card" : ".wrap tbody tr");
  const file = testInfo.outputPath("density.json");
  await writeFile(file, JSON.stringify(out, null, 2));
  await testInfo.attach("density", { path: file, contentType: "application/json" });

  // Liner rows are two-line, with year and length on the artist line (#204), so a row is one
  // row-min tall and the count is one text line. History and Up next each sit under a back
  // button / heading and keep the old rows.
  const budget = narrow
    ? { library: [250, 11], history: [176, 13] }
    : { library: [140, 14], history: [150, 17] };
  for (const [name, [top, rows]] of Object.entries(budget)) {
    expect(out[name].listTop, `${name} top`).toBeLessThanOrEqual(top);
    expect(out[name].rowsFullyVisible, `${name} rows`).toBeGreaterThanOrEqual(rows);
  }
  expect(out.upNext.listTop).toBeLessThanOrEqual(narrow ? 148 : 136);
  for (const list of Object.values(out)) expect(list.controlHeightMin).toBe(narrow ? 44 : 28);
});

test("the control size override replaces the pointer default and persists", async ({ page }) => {
  await dense(page);
  const add = page.locator("section.library .views .sort");
  const coarse = await page.evaluate(() => matchMedia("(pointer: coarse)").matches);
  const [auto, other, choice] = coarse ? [44, 28, "mouse"] : [28, 44, "touch"];
  expect((await add.boundingBox()).height).toBe(auto);
  await page.getByRole("button", { name: "menu" }).click();
  await page.getByLabel("Control size").selectOption(choice);
  await page.keyboard.press("Escape");
  expect((await add.boundingBox()).height).toBe(other);
  await page.reload();
  await expect(page.locator("section.library li.row").first()).toBeVisible();
  expect((await add.boundingBox()).height).toBe(other);
  await page.getByRole("button", { name: "menu" }).click();
  await expect(page.getByLabel("Control size")).toHaveValue(choice);
  await page.getByLabel("Control size").selectOption("auto");
  await page.keyboard.press("Escape");
  expect((await add.boundingBox()).height).toBe(auto);
});

test("every pane and the add target stay reachable across the column boundaries", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "desktop", "Widths are set explicitly");
  const reachable = locator => locator.evaluateAll(nodes => nodes.some(node => {
    const r = node.getBoundingClientRect();
    if (!r.width || r.bottom <= 0 || r.top >= innerHeight) return false;
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return !!top && (node.contains(top) || top.contains(node));
  }));
  for (const [width, columns] of [[767, 1], [768, 2], [1151, 2], [1152, 2]]) {
    await page.setViewportSize({ width, height: 900 });
    await dense(page);
    expect((await page.locator(".panes").evaluate(el => getComputedStyle(el).gridTemplateColumns.split(" "))).length, `${width}px columns`).toBe(columns);
    for (const [name, view, pane] of [["Library", "library", "section.library"], ["History", "history", "section.history"], ["Up next", "queue", "section.queue"]]) {
      await openView(page, view);
      expect(await reachable(page.locator(`${pane} li`)), `${width}px ${name}`).toBe(true);
      // Wide History shows no destination picker (the Library has the dock, Up next its own picker).
      if (view === "history" && width >= 768) continue;
      expect(await reachable(page.locator(".choose")), `${width}px add target on ${name}`).toBe(true);
    }
    await openView(page, "library");
    const bar = page.getByRole("toolbar", { name: "Playback controls" });
    for (const name of [/Pause/, "Next track", /This transition is wrong/]) {
      expect(await reachable(bar.getByRole("button", { name })), `${width}px ${name}`).toBe(true);
    }
  }
});

test("a fractional width just below the two-column boundary is still one column with every screen tab", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "desktop", "Widths are set explicitly");
  await page.setViewportSize({ width: 768, height: 900 });
  await dense(page);
  await page.locator("#app").evaluate(el => el.style.width = "767.9px");
  expect((await page.locator(".panes").evaluate(el => getComputedStyle(el).gridTemplateColumns.split(" "))).length).toBe(1);
  await expect(tab(page, "Up next")).toBeVisible();
  await expect(page.locator("section.library .choose")).toBeVisible();
});

test("a pane keeps its scroll position while another tab is shown", async ({ page }) => {
  await dense(page);
  const pane = page.locator(".pane.library");
  const position = () => pane.evaluate(el => ({
    top: el.scrollTop,
    first: [...el.querySelectorAll("li.row")].findIndex(row =>
      row.getBoundingClientRect().bottom > el.getBoundingClientRect().top),
  }));
  await page.evaluate(() => document.fonts.ready);
  await pane.evaluate(el => el.scrollTop = 300);
  const before = await position();
  expect(before.first).toBeGreaterThan(0);
  await openView(page, "history");
  await expect(pane).toBeHidden();
  await openView(page, "library");
  await expect(pane).toBeVisible();
  expect(await position()).toEqual(before);
});

test("the new-arrivals action is offered on every playback tab", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "narrow", "Tabs replace panes only below two columns");
  await dense(page);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.arrivals = [0, 1].map(i => ({ path: `/fixture/music/dense-${i}.mp3`, first_seen: `2026-09-01T00:00:0${i}Z` }));
    window.__uiFixture.setReply("list_new_arrivals", store.arrivals);
  });
  const banner = page.locator(".banner").getByRole("button");
  for (const view of ["library", "history", "queue"]) {
    await openView(page, view);
    await expect(banner).toBeInViewport({ ratio: 1 });
  }
});

for (const theme of ["light", "dark"]) {
  test(`NEW retains its library colors in ${theme} track details`, async ({ page }) => {
    await page.addInitScript(value => localStorage.setItem("funkot-player:theme-preference", value), theme);
    await dense(page);
    await page.evaluate(async () => {
      const { store } = await import("/src/lib/state.svelte.ts");
      store.arrivals = [{ path: store.libraryList[0].path, first_seen: "2026-09-01T00:00:00Z" }];
      window.__uiFixture.setReply("list_new_arrivals", store.arrivals);
    });
    const badge = page.locator(".row-open .new-badge").first();
    const colors = el => [getComputedStyle(el).backgroundColor, getComputedStyle(el).color];
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    const expected = await badge.evaluate(colors);
    await badge.click();
    const detail = page.locator(".detail .new-badge");
    await expect(detail).toBeVisible();
    expect(await detail.evaluate(colors)).toEqual(expected);
  });
}

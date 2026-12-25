import { test, expect } from "@playwright/test";
import { openView } from "./nav.mjs";

const COUNT = 900;
const HOUR = 3_600_000;

/// Plays number `from` onwards, newest first, one an hour: 24 rows a day.
async function setHistory(page, from, count = COUNT) {
  await page.evaluate(async ({ from, count, HOUR }) => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const newest = Date.UTC(2026, 5, 30, 23, 30);
    const plays = Array.from({ length: count }, (_, k) => {
      const i = from + k;
      return { track_hash: `hash-${i}`, path: `/fixture/music/play-${i}.mp3`, title: `Play ${i}`, artist: "DJ Example", missing: false, at_ms: newest - i * HOUR };
    });
    store.playHistory = {
      log_total: count,
      log: plays,
      tracks: plays.map(({ at_ms, ...row }) => ({ ...row, count: 1, last_played_ms: at_ms })),
    };
    window.__uiFixture.setReply("list_play_history", store.playHistory);
  }, { from, count, HOUR });
}

const rows = page => page.locator("section.history li.row");
const play = (page, i) => rows(page).filter({ has: page.getByText(`Play ${i}`, { exact: true }) });
const scrollTo = (page, part) => page.locator(".main").evaluate((el, part) => { el.scrollTop = el.scrollHeight * part; }, part);

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/");
  await expect(page.locator(".library li.row")).toHaveCount(6, { timeout: 15000 });
  await setHistory(page, 0);
  await openView(page, "history");
  await expect(play(page, 0)).toBeInViewport();
});

for (const view of ["By track", "In order"]) {
  test(`history ${view}: only rows near the view are mounted, and selection, menu and place survive scrolling`, async ({ page }) => {
    await page.getByRole("tab", { name: view, exact: true }).click();
    const section = page.locator("section.history");
    expect(await rows(page).count()).toBeLessThan(100);
    await page.getByRole("button", { name: "Select tracks" }).or(section.locator(".filter")).first().click();
    await play(page, 1).getByRole("checkbox").check();

    await scrollTo(page, 1);
    await expect(play(page, COUNT - 1)).toBeInViewport();
    await expect(play(page, 1)).toHaveCount(0);
    expect(await rows(page).count()).toBeLessThan(100);
    const [size, place] = view === "By track" ? [COUNT, COUNT] : [12, 12];
    await expect(play(page, COUNT - 1)).toHaveAttribute("aria-setsize", String(size));
    await expect(play(page, COUNT - 1)).toHaveAttribute("aria-posinset", String(place));
    await play(page, COUNT - 1).getByRole("checkbox").check();
    await play(page, COUNT - 1).click({ button: "right" });
    await expect(page.getByRole("menu")).toBeVisible();
    await page.keyboard.press("Escape");

    await scrollTo(page, 0);
    await expect(play(page, 1).getByRole("checkbox")).toBeChecked();
    await expect(play(page, 2).getByRole("checkbox")).not.toBeChecked();
    await section.locator(".selection-bar, .toolbar").getByRole("button", { name: /^Add 2 / }).click();
    await expect.poll(() => page.evaluate(() => JSON.stringify(window.__uiFixture.calls.filter(call => call.command === "playlist_command").at(-1)?.args ?? null)))
      .toMatch(/play-1\.mp3.*play-899\.mp3/);

    // A play recorded while an older part is on screen leaves that part where it is.
    await scrollTo(page, 0.5);
    await page.waitForTimeout(300);
    const watched = await rows(page).evaluateAll(els => els.find(el => el.getBoundingClientRect().top > 300).querySelector(".title").textContent);
    const top = () => rows(page).filter({ has: page.getByText(watched, { exact: true }) }).evaluate(el => el.getBoundingClientRect().top);
    const before = await top();
    await setHistory(page, -1);
    await page.waitForTimeout(300);
    expect(Math.abs(await top() - before)).toBeLessThan(2);
  });
}

test("history In order keeps each day's heading before its plays", async ({ page }) => {
  await page.getByRole("tab", { name: "In order", exact: true }).click();
  for (const part of [0, 0.3, 0.6, 1]) {
    await scrollTo(page, part);
    await page.waitForTimeout(100);
    const drawn = await page.locator("section.history").evaluate(section =>
      [...section.querySelectorAll("h3.day, li.row")].map(el => el.matches("h3") ? el.textContent : Number(el.querySelector(".title").textContent.slice(5))));
    const plays = drawn.filter(item => typeof item === "number");
    expect(plays).toEqual(plays.map((_, k) => plays[0] + k));
    expect(drawn.filter(item => typeof item === "string").length).toBeGreaterThan(0);
    drawn.forEach((item, k) => {
      if (typeof item === "number") return;
      const day = new Date(Date.UTC(2026, 5, 30) - (drawn[k + 1] ?? plays.at(-1) + 1) / 24 * 86_400_000);
      expect(item).toBe(`${day.getUTCMonth() + 1}/${day.getUTCDate()}/2026`);
    });
    for (const [k, item] of drawn.entries()) {
      if (k > 0 && typeof item === "number" && item % 24 === 0) expect(typeof drawn[k - 1]).toBe("string");
    }
  }
});

test("history shows a short list again after emptying while scrolled far down", async ({ page }) => {
  for (const view of ["By track", "In order"]) {
    await setHistory(page, 0);
    await page.getByRole("tab", { name: view, exact: true }).click();
    await scrollTo(page, 1);
    await expect(play(page, COUNT - 1)).toBeInViewport();
    await setHistory(page, 0, 0);
    await expect(page.locator("section.history .empty")).toBeVisible();
    await setHistory(page, 0, 6);
    await expect(rows(page)).toHaveCount(6);
    await expect(play(page, 0)).toBeInViewport();
  }
});

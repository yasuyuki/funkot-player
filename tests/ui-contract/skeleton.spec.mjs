import { test, expect } from "@playwright/test";
import { COPY, openFixture, openTab, reachable } from "./observe.mjs";

test("contract_screen_skeleton_keeps_navigation_work_and_playback", async ({ page }, testInfo) => {
  await openFixture(page);
  const banner = page.getByRole("banner");
  await expect(banner).toBeVisible();
  await expect(banner.getByRole("tablist", { name: COPY.en.screens })).toBeVisible();
  await expect(banner.getByRole("tab", { name: COPY.en.library, exact: true })).toBeVisible();
  await expect(banner.getByRole("tab", { name: COPY.en.upNext, exact: true })).toBeVisible();
  await expect(banner.getByRole("tab", { name: COPY.en.playlists, exact: true })).toBeVisible();
  await expect(page.getByRole("toolbar", { name: COPY.en.playback })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollHeight <= innerHeight + 1 || getComputedStyle(document.body).overflow !== "visible")).toBeTruthy();

  const playback = page.getByRole("toolbar", { name: COPY.en.playback });
  expect(await reachable(playback.getByRole("button", { name: COPY.en.start, exact: true }))).toBe(true);
  expect(await reachable(playback.getByRole("button", { name: COPY.en.next, exact: true }))).toBe(true);

  if (testInfo.project.name === "narrow") {
    await expect(page.getByRole("complementary", { name: COPY.en.addingTo })).toBeHidden();
    await openTab(page, COPY.en.upNext);
    await expect(page.getByRole("heading", { name: COPY.en.upNext })).toBeVisible();
  } else {
    await expect(page.getByRole("complementary", { name: COPY.en.addingTo })).toBeVisible();
  }
});

test("contract_wide_dock_matches_up_next", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "desktop", "The dock stands beside the library only on a wide screen");
  await openFixture(page);
  const dock = page.getByRole("complementary", { name: COPY.en.addingTo });
  await expect(dock).toBeVisible();
  const dockItems = await dock.getByRole("listitem").allInnerTexts();
  await openTab(page, COPY.en.upNext);
  await expect(page.getByRole("heading", { name: COPY.en.upNext })).toBeVisible();
  const upNextItems = await page.getByRole("listitem").allInnerTexts();
  expect(dockItems.length).toBeGreaterThan(0);
  expect(upNextItems.length).toBeGreaterThanOrEqual(dockItems.length);
  for (let i = 0; i < dockItems.length; i += 1) {
    const title = dockItems[i].trim().split(/\s+/)[0];
    expect(upNextItems[i], `dock row ${i}`).toContain(title);
    expect(dockItems[i], `up next row ${i}`).toContain(upNextItems[i].trim().split(/\s+/)[0]);
  }
});

import { test, expect } from "@playwright/test";
import {
  COPY, controlBoxes, density, fullyVisibleRows, loadDenseLibrary, openFixture, openTab, reachable,
} from "./observe.mjs";

test("contract_control_size_follows_the_input_kind", async ({ page }, testInfo) => {
  await openFixture(page);
  const viewport = density.conditions.viewports[testInfo.project.name];
  const min = density.control_min_size[viewport.input];
  const boxes = await controlBoxes(page);
  expect(boxes.length).toBeGreaterThan(0);
  for (const box of boxes) {
    expect(box.width, box.name).toBeGreaterThanOrEqual(min.width - 0.5);
    expect(box.height, box.name).toBeGreaterThanOrEqual(min.height - 0.5);
  }
});

test("contract_density_limits_hold_on_this_viewport", async ({ page }, testInfo) => {
  await openFixture(page);
  await loadDenseLibrary(page);
  const playback = page.getByRole("toolbar", { name: COPY.en.playback });
  for (const name of density.reachability.without_scrolling) {
    const label = name === "play_pause" ? COPY.en.start : COPY.en.next;
    const control = playback.getByRole("button", { name: label, exact: true });
    await expect(control).toBeVisible();
    expect(await reachable(control), name).toBe(true);
  }

  const libraryList = page.getByRole("list").filter({ has: page.getByRole("listitem").filter({ hasText: "Pulse" }) }).first();
  const libraryLimit = density.visible_rows.find((row) => row.screen === "library" && row.viewport === testInfo.project.name);
  expect(await fullyVisibleRows(page, libraryList)).toBeGreaterThanOrEqual(libraryLimit.min_rows);

  await openTab(page, COPY.en.upNext);
  const upNextLimit = density.visible_rows.find((row) => row.screen === "up_next" && row.viewport === testInfo.project.name);
  const upNextList = page.getByRole("list").first();
  if (await upNextList.getByRole("listitem").count() > upNextLimit.min_rows) {
    expect(await fullyVisibleRows(page, upNextList)).toBeGreaterThanOrEqual(upNextLimit.min_rows);
  } else {
    expect(await upNextList.getByRole("listitem").count()).toBeGreaterThan(0);
  }
});

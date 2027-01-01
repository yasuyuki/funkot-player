import { test, expect } from "@playwright/test";
import {
  COPY, clippedText, copyFor, density, enlargeText, openFixture, openTab, openTagEditor, openTrack,
  setLocale, unreachableControls,
} from "./observe.mjs";

async function showScreen(page, screen) {
  const copy = copyFor(await page.evaluate(() => document.documentElement.lang || "en"));
  if (screen === "library") {
    await openTab(page, copy.library);
    return;
  }
  if (screen === "up_next") {
    await openTab(page, copy.upNext);
    await expect(page.getByRole("heading", { name: copy.upNext })).toBeVisible();
    return;
  }
  await openTab(page, copy.library);
  if (screen === "detail") {
    await openTrack(page, "Pulse");
    return;
  }
  await openTagEditor(page, "Pulse");
}

for (const locale of density.conditions.locales) {
  for (const screen of density.conditions.screens) {
    test(`contract_enlarged_text_does_not_clip_or_block_controls ${screen} ${locale}`, async ({ page }) => {
      await openFixture(page);
      await setLocale(page, locale);
      await showScreen(page, screen);
      await enlargeText(page);
      const sample = page.getByRole("tab").first();
      expect(await sample.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(24);
      const exceptions = density.truncation_exceptions.filter((item) => item.screen === screen);
      expect(await clippedText(page, exceptions), `${screen} ${locale} clipped`).toEqual([]);
      expect(await unreachableControls(page), `${screen} ${locale} unreachable`).toEqual([]);
    });
  }
}

test("contract_enlarged_text_does_not_clip_or_block_controls", async ({ page }) => {
  await openFixture(page);
  await enlargeText(page);
  expect(density.text_enlargement.clipping).toBe("forbidden");
  await expect(page.getByRole("toolbar", { name: COPY.en.playback })).toBeVisible();
});

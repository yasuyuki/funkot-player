import { test, expect } from "@playwright/test";
import { COPY, openFixture, reachable } from "./observe.mjs";

const INSETS = { top: 48, bottom: 40, left: 0, right: 0 };

test("contract_overlays_stay_inside_the_safe_area", async ({ page }) => {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setSafeAreaInsetsOverride", { insets: INSETS });
  await openFixture(page);
  await page.getByRole("button", { name: "menu", exact: true }).click();
  const language = page.getByRole("button", { name: COPY.en.language, exact: true });
  await language.scrollIntoViewIfNeeded();
  await expect(language).toBeVisible();
  const box = await language.boundingBox();
  const height = page.viewportSize().height;
  expect(box.y).toBeGreaterThanOrEqual(INSETS.top);
  expect(box.y + box.height).toBeLessThanOrEqual(height - INSETS.bottom);
  expect(await reachable(language)).toBe(true);
});

import { test, expect } from "@playwright/test";
import { COPY, currentLocale, cycleLanguage, openFixture, setLocale } from "./observe.mjs";

test("contract_menu_language_calls_set_locale_and_applies", async ({ page }) => {
  await openFixture(page);
  expect(await currentLocale(page)).toBe("en");
  await cycleLanguage(page);
  await expect.poll(() => currentLocale(page)).toBe("ja");
  await expect(page.getByRole("tab", { name: COPY.ja.library, exact: true })).toBeVisible();
  const first = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "set_locale"));
  expect(first.at(-1)?.args).toEqual({ locale: "ja" });
  expect(await page.evaluate(() => window.__uiFixture.calls.some((call) => call.command === "get_locale"))).toBe(true);

  await setLocale(page, "id");
  await expect(page.getByRole("tab", { name: COPY.id.library, exact: true })).toBeVisible();
  const second = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "set_locale"));
  expect(second.at(-1)?.args).toEqual({ locale: "id" });

  await setLocale(page, "en");
  await expect(page.getByRole("tab", { name: COPY.en.library, exact: true })).toBeVisible();
});

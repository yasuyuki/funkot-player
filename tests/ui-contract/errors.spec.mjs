import { test, expect } from "@playwright/test";
import { COPY, openFixture, openTagEditor } from "./observe.mjs";

test("contract_failed_setting_save_keeps_the_visible_value", async ({ page }) => {
  await openFixture(page);
  const menu = page.getByRole("button", { name: "menu", exact: true });
  await menu.click();
  const off = page.getByRole("button", { name: COPY.en.allowOff, exact: true });
  await expect(off).toBeVisible();
  await page.evaluate(() => window.__uiFixture.failNext("set_allow_non_funkot", "synthetic save failure"));
  await off.click();
  await expect(page.getByRole("status")).toContainText("synthetic save failure");
  await menu.click();
  await expect(page.getByRole("button", { name: COPY.en.allowOff, exact: true })).toBeVisible();
});

test("contract_boundary_failure_shows_alert_and_retry", async ({ page }) => {
  await openFixture(page);
  await openTagEditor(page, "Pulse");
  const editor = page.getByRole("complementary", { name: COPY.en.tagEditor("Pulse") });
  const entry = editor.getByRole("combobox", { name: COPY.en.tagEntry });
  await entry.fill("Keep this draft after failure");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    window.__uiFixture.setReply("update_track_tags", null);
    window.__uiFixture.failNext("update_track_tags", { code: "persist_failed", message: "synthetic failure" });
  });
  await editor.getByRole("button", { name: COPY.en.saveOne, exact: true }).click();
  await expect(editor.getByRole("alert")).toBeVisible();
  await expect(editor.getByRole("button", { name: COPY.en.saveOne, exact: true })).toBeVisible();
  await expect(editor.getByRole("region", { name: "Changes to save" }).getByText("+ Keep this draft after failure", { exact: true })).toBeVisible();
});

test("contract_scan_save_warning_keeps_readable_tracks", async ({ page }) => {
  await openFixture(page);
  await expect(page.getByRole("listitem").filter({ hasText: "Pulse" }).first()).toBeVisible();
  await page.evaluate(() => {
    window.__uiFixture.setReply("refresh_library", {
      rows: [{
        path: "/synthetic/readable.wav", content_hash: "a".repeat(64),
        title: "Readable after failed save", artist: "Fixture", duration_secs: 120,
        analyzed: true, is_funkot: true, label: null,
        intro_bars: 32, outro_structure_bars: 32, outro_bars: 32,
        intro_manual: false, outro_manual: false, intro_low_confidence: false,
        outro_low_confidence: false, played_at_ms: null, added_order: 1,
      }],
      scanId: 3,
      persistence_error: "cannot save hash-index.json: synthetic write failure",
    });
  });
  await page.getByRole("button", { name: "menu", exact: true }).click();
  await page.getByRole("button", { name: COPY.en.rescan, exact: true }).click();
  await expect(page.getByRole("listitem").filter({ hasText: "Readable after failed save" })).toBeVisible();
  await page.getByRole("button", { name: "menu", exact: true }).click();
  await page.getByRole("banner").getByRole("button", { name: COPY.en.showLog, exact: true }).click();
  await expect(page.getByText("synthetic write failure")).toBeVisible();
});

import { test, expect } from "@playwright/test";
import { COPY, openFixture, openTab, openTagEditor, openTrack } from "./observe.mjs";

test("contract_library_detail_editor_and_up_next_show_required_actions", async ({ page }) => {
  await openFixture(page);
  await expect(page.getByRole("combobox")).toBeVisible();
  await expect(page.getByRole("listitem").filter({ hasText: "Pulse" }).first()).toBeVisible();
  await expect(page.getByRole("button", { name: /Add Pulse to / })).toBeVisible();

  await openTrack(page, "Pulse");
  const detail = page.getByRole("complementary", { name: COPY.en.detail });
  await expect(detail.getByRole("heading", { name: "Pulse" })).toBeVisible();
  await expect(detail.getByRole("button", { name: COPY.en.edit, exact: true })).toBeVisible();

  await openTagEditor(page, "Pulse");
  const editor = page.getByRole("complementary", { name: COPY.en.tagEditor("Pulse") });
  await expect(editor.getByRole("heading", { name: COPY.en.tagEditor("Pulse") })).toBeVisible();
  await expect(editor.getByRole("combobox", { name: COPY.en.tagEntry })).toBeVisible();
  await expect(editor.getByRole("button", { name: "Save", exact: true })).toBeVisible();

  await page.keyboard.press("Escape");
  await openTab(page, COPY.en.upNext);
  await expect(page.getByRole("heading", { name: COPY.en.upNext })).toBeVisible();
  await expect(page.getByRole("listitem").first()).toBeVisible();
  await expect(page.getByRole("toolbar", { name: COPY.en.playback }).getByRole("button", { name: COPY.en.next })).toBeVisible();
});

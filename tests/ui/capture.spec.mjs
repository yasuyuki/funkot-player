import { test, expect } from "@playwright/test";
import { openView } from "./nav.mjs";

test("Library and tag review states", async ({ page }, testInfo) => {
  const errors = [];
  page.on("pageerror", error => errors.push(String(error)));
  page.on("console", message => { if (message.type() === "error") errors.push(message.text()); });
  await page.clock.setFixedTime(new Date("2026-01-01T00:00:00Z"));
  await page.goto("/tests/ui/");
  const library = page.locator("section.library");
  await expect(library.locator("li.row")).toHaveCount(6, { timeout: 15000 });
  // Rows no longer carry a tag summary; the production year column is what remains of it.
  await expect(library.locator(".year")).toHaveCount(6);
  await expect(library.locator(".year").filter({ hasText: "2024" })).toHaveCount(2);
  const entry = library.getByRole("combobox", { name: "Search by year, tag or text" });
  await expect(entry).toHaveAttribute("aria-expanded", "false");
  await expect(library.locator("#search-sheet")).toHaveCount(0);
  await page.evaluate(() => document.fonts.ready);

  async function capture(name) {
    await page.mouse.move(0, 0);
    await page.evaluate(() => window.scrollTo(0, 0));
    const path = testInfo.outputPath(`${testInfo.project.name}-${name}.jpg`);
    await page.screenshot({ path, quality: 70, fullPage: false, animations: "disabled", caret: "hide" });
    await testInfo.attach(name, { path, contentType: "image/jpeg" });
  }
  await capture("library");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const arrivals = [1, 2, 3, 4].map((i) => ({ path: `/fixture/music/track-${i}.mp3`, first_seen: `2026-09-01T00:00:0${i}Z` }));
    const active = {
      ...store.queue,
      playlist: {
        ...store.queue.playlist,
        rows: [
          { entry_id: "prepared-arrival", path: arrivals[0].path, title: "Pulse", artist: "DJ Example", status: "prepared", reason: null },
          { entry_id: "pending-arrival", path: arrivals[1].path, title: "Midnight", artist: "DJ Example", status: "pending", reason: null },
        ],
      },
    };
    store.arrivals = arrivals;
    store.queue = active;
    window.__uiFixture.setReply("list_new_arrivals", arrivals);
    window.__uiFixture.setReply("playlist_command", { created_id: null, undo_id: null, added: 2, rejected: 0, skipped: 0 });
    window.__uiFixture.setReply("queue_state", active);
  });
  const arrivalsBanner = page.getByRole("button", { name: /Append 2 new tracks to Night set/ });
  await expect(arrivalsBanner).toBeVisible();
  await capture("arrivals-playlist");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const normal = { ...store.queue, source: { playlist_id: null, generation: 3, revision: 5 }, playlist: null };
    store.queue = normal;
    window.__uiFixture.setReply("queue_state", normal);
  });
  await expect(page.getByRole("button", { name: "Put 4 new tracks at the front of the queue" })).toBeVisible();
  await capture("arrivals-normal");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const preAdd = { ...store.queue, source: { playlist_id: "night", generation: 2, revision: 4 }, playlist: {
      id: "night", name: "Night set with an intentionally very long name", revision: 4, run_id: 2, total: 5, ended: false, skipped: 0,
      rows: [
        { entry_id: "prepared-arrival", path: "/fixture/music/track-1.mp3", title: "Pulse", artist: "DJ Example", status: "prepared", reason: null },
        { entry_id: "pending-arrival", path: "/fixture/music/track-2.mp3", title: "Midnight", artist: "DJ Example", status: "pending", reason: null },
      ],
    } };
    store.queue = preAdd;
    window.__uiFixture.setReply("queue_state", preAdd);
  });
  await expect(arrivalsBanner).toBeVisible();
  await page.evaluate(() => window.__uiFixture.delayNext("playlist_command"));
  await arrivalsBanner.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("queue_state", {
      ...store.queue,
      playlist: {
        ...store.queue.playlist,
        rows: [...store.queue.playlist.rows,
          { entry_id: "added-c", path: "/fixture/music/track-3.mp3", title: "Dawn", artist: "A", status: "pending", reason: null },
          { entry_id: "added-d", path: "/fixture/music/track-4.mp3", title: "Afterglow", artist: "Studio Example", status: "pending", reason: null },
        ],
      },
    });
    window.__uiFixture.resolve("playlist_command", { created_id: null, undo_id: null, added: 2, rejected: 0, skipped: 0 });
  });
  await expect(arrivalsBanner).toHaveCount(0);
  await capture("arrivals-added");
  const queue = page.locator("section.queue");
  await openView(page, "queue");
  await expect(queue).toBeVisible();
  await expect(library).toBeHidden();
  await capture("playlist-active");
  await openView(page, "library");
  if (testInfo.project.name === "desktop") {
    await page.setViewportSize({ width: 1024, height: 900 });
    // Two columns: the library with the "Adding to" dock beside it.
    const dock = page.locator("aside.dock");
    await expect(library).toBeVisible();
    await expect(dock).toBeVisible();
    const left = await library.boundingBox(), right = await dock.boundingBox();
    expect(left && right && left.x + left.width <= right.x).toBeTruthy();
    await capture("playlist-two-column");
    // The dock's picker stays inside the dock, so the pane neither clips it nor scrolls sideways (#204).
    await dock.locator(".source .choose").click();
    const picker = dock.getByRole("dialog", { name: "Choose what plays next" });
    await expect(picker).toBeVisible();
    const pane = await page.locator(".pane.dock").boundingBox(), box = await picker.boundingBox();
    expect(box.x).toBeGreaterThanOrEqual(pane.x);
    expect(box.x + box.width).toBeLessThanOrEqual(pane.x + pane.width);
    expect(await page.locator(".pane.dock").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    await capture("dock-picker");
    await page.keyboard.press("Escape");
    await expect(picker).toHaveCount(0);
    await openView(page, "history");
    await expect(page.locator("section.history")).toBeVisible();
    await openView(page, "library");
    await page.setViewportSize({ width: 1280, height: 900 });
  }
  await openView(page, "queue");
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Show and edit all tracks" }).click();
  await expect(queue.getByText(/Played/)).toBeVisible();
  await expect(queue.getByText("The file is missing.")).toBeVisible();
  await capture("playlist-full-edit");
  await queue.getByRole("button", { name: "Close" }).click();
  await queue.locator(".source .choose").click();
  await queue.getByRole("button", { name: "Browse Empty list" }).click();
  await expect(page.getByRole("tab", { name: "Playlists", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(queue.getByText("Editing playlist: Empty list")).toBeVisible();
  await capture("playlist-inactive-edit");
  await queue.getByRole("button", { name: "Close" }).click();
  await openView(page, "queue");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, playlist: { ...store.queue.playlist, rows: [], ended: true, skipped: 2 } };
    store.catalog = { ...store.catalog, active_id: "night" };
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
  });
  await expect(queue.getByRole("button", { name: "Play the playlist from the top (after the current song)" })).toBeVisible();
  await capture("playlist-ended-empty");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, playlist: null, source: { playlist_id: null, generation: 3, revision: 5 } };
    store.catalog = { ...store.catalog, active_id: null };
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
  });
  await expect(queue.getByText("Queue is empty — auto-select keeps going", { exact: true })).toBeVisible();
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Save queue as playlist" }).click();
  await expect(queue.getByRole("textbox")).toBeVisible();
  await expect(queue.getByText(/The current song is excluded/)).toBeVisible();
  await capture("playlist-normal-save");
  await page.keyboard.press("Escape");
  if (testInfo.project.name === "narrow") {
    await openView(page, "library");
    await library.locator(".source .choose").click();
    await expect(page.getByRole("dialog", { name: "Choose what plays next" })).toBeVisible();
    await capture("playlist-selector");
    await page.keyboard.press("Escape");
    await openView(page, "queue");
  }
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.catalog = { ...store.catalog, store_status: "corrupt" };
    store.queue = { ...store.queue, playlist_store_status: "corrupt" };
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
  });
  await expect(queue.getByRole("alert")).toContainText("read-only");
  await capture("playlist-save-error");
  await openView(page, "library");
  // One entry: typing offers the tag and the text as separate options; Enter takes the tag.
  await entry.fill("funk");
  const options = library.getByRole("listbox", { name: "Search options" });
  await expect(options.getByRole("option")).toHaveCount(2);
  await capture("search-options");
  await entry.press("Enter");
  await expect(library.locator("li.row")).toHaveCount(5);
  await expect(library.locator('[data-feedback="query"]')).toContainText("Added Funkot. 5 tracks.");
  await capture("search");
  await library.getByRole("button", { name: /^Conditions 1/ }).click();
  const sheet = library.locator("#search-sheet");
  await sheet.getByRole("checkbox", { name: /Only tracks without a production year/ }).check();
  await expect(library.locator("li.row")).toHaveCount(3);
  await entry.fill("2024");
  await expect(options.getByRole("option", { name: /^Year 2024/ })).toBeVisible();
  await entry.press("Enter");
  await expect(library.locator("li.row")).toHaveCount(0);
  await expect(library.getByRole("status").filter({ hasText: "cannot match 2024" })).toBeVisible();
  await capture("search-zero");
  await library.getByRole("button", { name: /^Pause No production year/ }).first().click();
  await expect(library.locator("li.row")).toHaveCount(2);
  await expect(sheet.getByRole("button", { name: /^Resume No production year/ })).toHaveAttribute("aria-pressed", "true");
  await capture("search-sheet");
  await sheet.getByRole("button", { name: "Remove all", exact: true }).click();
  await expect(library.locator("li.row")).toHaveCount(6);
  // Track detail and the tag editor share the track panel.
  await library.getByRole("button", { name: /^Midnight on the coast/ }).click();
  const panel = page.locator("aside.track-panel");
  await expect(panel.getByRole("heading", { name: /^Midnight on the coast/ })).toBeFocused();
  await expect(panel.locator(".summary")).toBeVisible();
  await expect(panel.locator(".summary")).toContainText("Length 4:17");
  await capture("detail");
  await panel.getByRole("button", { name: "Edit tags and year", exact: true }).click();
  await expect(panel.getByRole("heading", { name: /^Edit tags: Midnight/ })).toBeVisible();
  await capture("tag-editor");
  await panel.getByRole("button", { name: "Remove Funkot", exact: true }).click();
  await expect(panel.getByText("− Funkot", { exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "Undo the change to Funkot", exact: true }).click();
  await panel.getByRole("radio", { name: "Set year", exact: true }).check();
  await panel.getByRole("textbox", { name: "Set year", exact: true }).fill("20");
  await expect(panel.getByText("Enter a four-digit year such as 2015.", { exact: true })).toBeVisible();
  await panel.getByRole("radio", { name: "Keep as is", exact: true }).check();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.trackTags = { ...store.trackTags, revision: "changed-elsewhere", store_status: "invalid" };
  });
  await expect(panel.getByRole("alert").filter({ hasText: "read-only" })).toBeVisible();
  await expect(panel.getByText("Tags changed elsewhere", { exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "Reload tags", exact: true }).click();
  await expect(panel.getByText("Tags reloaded", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(panel.getByRole("button", { name: "Edit tags and year", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  await expect(library.getByRole("button", { name: /^Midnight on the coast/ })).toBeFocused();
  await library.getByRole("button", { name: "Select several tracks", exact: true }).click();
  await library.getByRole("checkbox", { name: "Select Pulse", exact: true }).check();
  await library.getByRole("checkbox", { name: "Select Dawn", exact: true }).check();
  await library.getByRole("button", { name: "Edit visible selected (2)", exact: true }).click();
  await expect(panel.getByRole("heading", { name: "Edit tags: 2 selected", exact: true })).toBeVisible();
  await expect(panel.getByText(/^Editing these 2 tracks/)).toBeVisible();
  await capture("tag-editor-selected-multiple");
  await expect(panel.getByRole("radio", { name: "Keep as is", exact: true })).toBeChecked();
  await page.keyboard.press("Escape");
  expect(errors).toEqual([]);
});

import { test, expect } from "@playwright/test";
import { openView } from "./nav.mjs";

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/");
  await expect(page.locator(".library li.row")).toHaveCount(6, { timeout: 15000 });
});

test("favorites deduplicate by content identity without changing the playback source", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const first = store.libraryList[0];
    const duplicate = { ...first, path: "/fixture/music/pulse-copy.mp3", title: "Pulse copy" };
    store.library = new Map([...store.library, [duplicate.path, duplicate]]);
    store.player = { ...store.player, phase: "playing", now_playing: first.path, playback_started_frames: 48000 };
    store.catalog = { ...store.catalog, favorite_hashes: [] };
    window.__uiFixture.setReply("player_state", store.player);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
    window.__uiFixture.setReply("playlist_entries_favorites", {
      id: "favorites", name: "Favorites", revision: 2, run_id: 1, total: 1, ended: false, skipped: 0,
      rows: [
        { entry_id: "favorite-pulse", path: first.path, title: first.title, artist: first.artist, status: "played", reason: null },
      ],
    });
  });
  const library = page.locator("section.library");
  // Library rows carry no favorite button: the playback bar's heart toggles the playing track and
  // the row context menu shows each row's favorite state.
  const bar = page.getByRole("toolbar", { name: "Playback controls" });
  const add = bar.getByRole("button", { name: "Add Pulse to Favorites" });
  const remove = bar.getByRole("button", { name: "Remove Pulse from Favorites" });
  const rowFavorite = async (title) => {
    await library.locator("li.row").filter({ has: page.locator(".title-text", { hasText: new RegExp(`^${title}$`) }) }).click({ button: "right" });
    const item = page.getByRole("menuitemcheckbox", { name: "Favorites" });
    const checked = await item.getAttribute("aria-checked");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    return checked;
  };
  await expect(add).toBeEnabled();
  expect(await rowFavorite("Pulse")).toBe("false");
  expect(await rowFavorite("Pulse copy")).toBe("false");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("playlist_catalog", { ...store.catalog, favorite_hashes: ["1".repeat(64)] });
  });
  await add.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  expect(await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.action)).toEqual({
    kind: "set_favorite", track: { path: "/fixture/music/track-1.mp3", expected_hash: "1".repeat(64) }, favorite: true,
  });
  await expect(remove).toHaveCount(1);
  expect(await rowFavorite("Pulse")).toBe("true");
  expect(await rowFavorite("Pulse copy")).toBe("true");
  const capture = testInfo.outputPath(`${testInfo.project.name}-favorites.jpg`);
  await page.screenshot({ path: capture, quality: 70, fullPage: false, animations: "disabled" });
  await testInfo.attach("favorites", { path: capture, contentType: "image/jpeg" });
  await page.evaluate(() => window.__uiFixture.failNext("playlist_command", { code: "persist_failed", message: "synthetic save failure" }));
  await remove.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(2);
  await expect(remove).toBeVisible();
  await expect(page.getByRole("status")).toContainText("Could not save the playlist.");
  expect(await page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.queue.source.playlist_id)).toBe("night");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  const queue = page.locator("section.queue");
  const pickerHost = testInfo.project.name === "narrow" ? library : queue;
  await openView(page, testInfo.project.name === "narrow" ? "library" : "queue");
  await pickerHost.locator(".source .choose").click();
  await pickerHost.getByRole("button", { name: "Browse Favorites" }).click();
  await expect(queue.getByText("Editing playlist: Favorites")).toBeVisible();
  await expect(queue.locator(".playlist-row")).toHaveCount(1);
  await expect(queue.getByText("Played", { exact: true })).toBeVisible();
  if (testInfo.project.name === "narrow") {
    const back = await queue.locator(".back").boundingBox();
    const menu = await queue.getByRole("button", { name: "Playlist actions" }).boundingBox();
    expect(menu.y).toBe(back.y);
    expect(menu.x).toBeGreaterThanOrEqual(back.x + back.width);
  }
  const listCapture = testInfo.outputPath(`${testInfo.project.name}-favorites-list.jpg`);
  await page.screenshot({ path: listCapture, quality: 70, fullPage: false, animations: "disabled" });
  await testInfo.attach("favorites-list", { path: listCapture, contentType: "image/jpeg" });
  expect(await page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.queue.source.playlist_id)).toBe("night");
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await expect(queue.getByRole("button", { name: "Rename", exact: true })).toHaveCount(0);
  await expect(queue.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);

  await openView(page, "library");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("playlist_catalog", { ...store.catalog, favorite_hashes: [] });
    window.__uiFixture.setReply("playlist_entries_favorites", {
      id: "favorites", name: "Favorites", revision: 3, run_id: 1, total: 0, ended: false, skipped: 0, rows: [],
    });
  });
  await remove.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(3);
  await expect(add).toBeVisible();
  // The browsed Favorites list (still open under the Playlists tab) follows the change.
  await openView(page, "playlists");
  await expect(queue.getByText("Editing playlist: Favorites")).toBeVisible();
  await expect(queue.locator(".playlist-row")).toHaveCount(0);
  await openView(page, "library");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.catalog = { ...store.catalog, store_status: "corrupt" };
    store.queue = { ...store.queue, playlist_store_status: "corrupt" };
    // A refresh still in flight from the favorite command must not bring back a ready store.
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await expect(add).toBeDisabled();
  await library.locator("li.row").first().click({ button: "right" });
  await expect(page.getByRole("menuitemcheckbox", { name: "Favorites" })).toBeDisabled();
  await page.keyboard.press("Escape");
});

test("a delayed add keeps its clicked source target across a switch", async ({ page }) => {
  await page.evaluate(() => {
    window.__uiFixture.delayNext("playlist_command");
  });
  await page.locator("section.library li.row").first().getByRole("button", { name: /Add Pulse to Night set/ }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const target = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.target);
  expect(target).toEqual({ playlist_id: "night", generation: 2, revision: 4 });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const normal = { ...store.queue, source: { playlist_id: null, generation: 3, revision: 5 }, playlist: null };
    window.__uiFixture.setReply("queue_state", normal);
    store.queue = normal;
    window.__uiFixture.resolve("playlist_command", { created_id: null, undo_id: null, added: 1, rejected: 0, skipped: 0 });
  });
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.queue?.source?.playlist_id)).toBeNull();
  // The result is drawn next to the row that was added (#199 decision 6).
  await expect(page.locator("section.library li.row").first().locator("[data-feedback=row]").getByText(/^To Night set with an intentionally very long name:/)).toBeVisible();
});

test("a late browse response cannot replace a newer inactive list", async ({ page }) => {
  await page.evaluate(() => {
    window.__uiFixture.delayNext("playlist_entries");
    void import("/src/lib/state.svelte.ts").then(({ store }) => store.browsePlaylist("night"));
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_entries").length)).toBe(1);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    await store.browsePlaylist("empty");
    window.__uiFixture.resolve("playlist_entries", { id: "night", name: "Late night", revision: 4, run_id: 2, total: 0, ended: false, skipped: 0, rows: [] });
  });
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.browsedPlaylist?.id)).toBe("empty");
});

test("creation reports a refused source switch while preserving the created list", async ({ page }, testInfo) => {
  await openView(page, "queue");
  const queue = page.locator("section.queue");
  await queue.locator(".source .choose").click();
  await queue.getByRole("textbox", { name: "New playlist name" }).fill("Saved set");
  await page.evaluate(() => {
    window.__uiFixture.delayNext("playlist_command");
  });
  await queue.getByRole("button", { name: "Create and use" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.failNext("playlist_command", { code: "transition_in_progress", message: "transition" });
    window.__uiFixture.setReply("queue_state", { ...store.queue, catalog_revision: 5 });
    window.__uiFixture.setReply("playlist_catalog", { ...store.catalog, revision: 5, lists: [...store.catalog.lists, { id: "saved", name: "Saved set", revision: 1, total: 0, remaining: 0 }] });
    window.__uiFixture.resolve("playlist_command", { created_id: "saved", undo_id: null, added: 0, rejected: 0, skipped: 0 });
  });
  await expect(page.getByText(/Created “Saved set”, but could not switch/)).toBeVisible();
  const actions = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").map((call) => call.args.request.action));
  expect(actions).toEqual([{ kind: "create", name: "Saved set" }, { kind: "select", id: "saved" }]);
  await expect(queue.getByRole("button", { name: /^Saved set / })).toBeVisible();
  await expect(queue.getByRole("dialog", { name: "Choose what plays next" })).toBeVisible();
});

test("inactive full editor changes its own occurrences without switching the source", async ({ page }, testInfo) => {
  await page.evaluate(() => window.__uiFixture.setReply("playlist_entries_empty", {
    id: "empty", name: "Other set", revision: 1, run_id: 1, total: 2, ended: false, skipped: 0,
    rows: [
      { entry_id: "first", path: "/fixture/music/track-1.mp3", title: "Pulse", artist: "DJ Example", status: "played", reason: null },
      { entry_id: "again", path: "/fixture/music/track-1.mp3", title: "Pulse", artist: "DJ Example", status: "current", reason: null },
    ],
  }));
  const queue = page.locator("section.queue");
  const pickerHost = testInfo.project.name === "narrow" ? page.locator("section.library") : queue;
  await openView(page, testInfo.project.name === "narrow" ? "library" : "queue");
  await pickerHost.locator(".source .choose").click();
  await pickerHost.getByRole("button", { name: "Browse Empty list" }).click();
  await expect(queue).toBeVisible();
  await expect(queue.locator("li.row")).toHaveCount(2);
  await queue.locator("li.row").first().getByRole("button", { name: "Select Pulse" }).click();
  await queue.locator(".selection-toolbar").getByRole("button", { name: "Move down" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const action = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.action);
  expect(action).toEqual({ kind: "move", id: "empty", entry_id: "first", to: 1, scope: "all" });
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.queue.source.playlist_id)).toBe("night");
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(queue.getByRole("dialog", { name: "Delete" })).toBeVisible();
  await queue.getByRole("textbox").fill("Other set");
  await queue.getByRole("dialog", { name: "Delete" }).getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(2);
  const actions = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").map((call) => call.args.request.action));
  expect(actions[1]).toEqual({ kind: "delete", id: "empty", confirm_name: "Other set" });
  expect(actions.some((item) => item.kind === "select")).toBe(false);
});

test("the displayed source list is deleted from its menu and the dialog explains the switch and failures", async ({ page }, testInfo) => {
  const queue = page.locator("section.queue");
  await openView(page, "queue");
  const name = "Night set with an intentionally very long name";
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Delete", exact: true }).click();
  const dialog = queue.getByRole("dialog", { name: "Delete" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("Playback will switch to the queue.");
  await dialog.getByRole("textbox").fill(name);
  await page.evaluate(() => window.__uiFixture.failNext("playlist_command", { code: "busy" }));
  await dialog.getByRole("button", { name: "Delete" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("Playlist editing is busy.");
  await expect(dialog.getByRole("alert")).toBeInViewport();
  const path = testInfo.outputPath(`${testInfo.project.name}-delete-source-failure.png`);
  await page.screenshot({ path, animations: "disabled" });
  await testInfo.attach("delete-source-failure", { path, contentType: "image/png" });
  await dialog.getByRole("button", { name: "Delete" }).click();
  await expect(dialog).toHaveCount(0);
  const actions = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").map((call) => call.args.request.action));
  expect(actions).toEqual([
    { kind: "delete", id: "night", confirm_name: name },
    { kind: "delete", id: "night", confirm_name: name },
  ]);
});

test("normal queue stays addable when playlist data is read-only", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, source: { playlist_id: null, generation: 3, revision: 5 }, playlist: null, playlist_store_status: "corrupt" };
    store.catalog = { ...store.catalog, active_id: null, store_status: "corrupt" };
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
  });
  await expect(page.locator(".library li.row").first().getByRole("button", { name: "Add Pulse to Queue" })).toBeEnabled();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, source: { playlist_id: "night", generation: 4, revision: 6 }, playlist_store_status: "corrupt" };
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await expect(page.locator(".library li.row").first().locator(".add")).toBeDisabled();
});

test("rename dialog keeps the list it opened for when browse changes", async ({ page }, testInfo) => {
  await openView(page, "queue");
  const queue = page.locator("section.queue");
  await queue.locator(".source .choose").click();
  await queue.getByRole("button", { name: "Browse Empty list" }).click();
  await expect(queue.getByText("Editing playlist: Empty list")).toBeVisible();
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Rename" }).click();
  await queue.getByRole("dialog", { name: "Rename" }).getByRole("textbox").fill("Renamed other set");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.browsedPlaylist = store.activePlaylist;
  });
  await queue.getByRole("dialog", { name: "Rename" }).getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const action = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.action);
  expect(action).toEqual({ kind: "rename", id: "empty", name: "Renamed other set" });
});

test("new-arrivals banner excludes the incoming playlist track during a crossfade", async ({ page }) => {
  const count = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const arrivals = [1, 2].map((i) => ({ path: "/fixture/music/track-" + i + ".mp3", first_seen: "2026-09-01T00:00:00Z" }));
    const player = { ...store.player, now_playing: arrivals[0].path };
    const queue = {
      ...store.queue,
      playlist: { ...store.queue.playlist, rows: [] },
      in_flight: [{ entry_id: "incoming", path: arrivals[1].path, origin: "manual" }],
    };
    store.arrivals = arrivals;
    store.player = player;
    store.queue = queue;
    window.__uiFixture.setReply("player_state", player);
    window.__uiFixture.setReply("queue_state", queue);
    window.__uiFixture.setReply("list_new_arrivals", arrivals);
    return store.actionableNewArrivalCount;
  });
  expect(count).toBe(0);
  await expect(page.getByRole("button", { name: /Append .*new track/ })).toHaveCount(0);
});

test("new-arrivals banner appends only missing tracks to its active playlist", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const arrivals = [1, 2, 3, 4].map((i) => ({ path: `/fixture/music/track-${i}.mp3`, first_seen: `2026-09-01T00:00:0${i}Z` }));
    const active = {
      ...store.queue,
      playlist: {
        ...store.queue.playlist,
        rows: [
          { entry_id: "prepared-arrival", path: arrivals[0].path, title: "Pulse", artist: "DJ Example", status: "prepared", reason: null },
          { entry_id: "preparing-arrival", path: arrivals[1].path, title: "Midnight", artist: "DJ Example", status: "preparing", reason: null },
        ],
      },
    };
    store.arrivals = arrivals;
    store.queue = active;
    window.__uiFixture.setReply("list_new_arrivals", arrivals);
    window.__uiFixture.setReply("playlist_command", { created_id: null, undo_id: null, added: 2, rejected: 0, skipped: 0 });
    window.__uiFixture.setReply("queue_state", active);
  });
  const banner = page.getByRole("button", { name: /Append 2 new tracks to Night set/ });
  await expect(banner).toBeVisible();
  await page.evaluate(() => window.__uiFixture.delayNext("playlist_command"));
  await banner.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const request = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request);
  expect(request.target).toEqual({ playlist_id: "night", generation: 2, revision: 4 });
  expect(request.action).toEqual({
    kind: "append",
    tracks: [
      { path: "/fixture/music/track-3.mp3", expected_hash: "3".repeat(64) },
      { path: "/fixture/music/track-4.mp3", expected_hash: "4".repeat(64) },
    ],
    mode: "arrivals",
  });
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
  await expect(banner).toHaveCount(0);
});

test("new-arrivals banner keeps the catalog playlist destination while details load", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const arrivals = [3, 4].map((i) => ({ path: `/fixture/music/track-${i}.mp3`, first_seen: `2026-09-01T00:00:0${i}Z` }));
    const loadingDetails = { ...store.queue, playlist: null };
    store.arrivals = arrivals;
    store.queue = loadingDetails;
    window.__uiFixture.setReply("list_new_arrivals", arrivals);
    window.__uiFixture.setReply("queue_state", loadingDetails);
    window.__uiFixture.setReply("playlist_command", { created_id: null, undo_id: null, added: 2, rejected: 0, skipped: 0 });
  });
  const banner = page.getByRole("button", { name: /Append 2 new tracks to Night set/ });
  await expect(banner).toBeVisible();
  await banner.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const request = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request);
  expect(request.target).toEqual({ playlist_id: "night", generation: 2, revision: 4 });
  expect(request.action).toMatchObject({ kind: "append", mode: "arrivals" });
});

test("source label and add target stay normal while a stale catalog reply is delayed", async ({ page }, testInfo) => {
  const baseline = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_catalog").length);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.delayNext("playlist_catalog");
    store.queue = { ...store.queue, playlist: null, source: { playlist_id: null, generation: 3, revision: 5 }, catalog_revision: 5 };
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_catalog").length), { timeout: 10000 }).toBeGreaterThan(baseline);
  const add = page.locator("section.library li.row").first().getByRole("button", { name: "Add Pulse to Queue" });
  await expect(add).toBeEnabled();
  await add.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const target = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.target);
  expect(target.playlist_id).toBeNull();
  await expect(page.locator("section.library li.row").first().locator("[data-feedback=row]").getByText(/^To Queue:/)).toBeVisible();
  await page.evaluate(() => window.__uiFixture.resolve("playlist_catalog", { revision: 4, active_id: "night", generation: 2, store_status: "ready", lists: [{ id: "night", name: "Old night", revision: 4, total: 5, remaining: 2 }] }));
  await expect(add).toBeEnabled();
});

test("remaining time follows the mix share and countdown, including repeated entries", async ({ page }) => {
  await openView(page, "queue");
  const queue = page.locator("section.queue");
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Show and edit all tracks" }).click();
  await expect(queue.locator(".playlist-row")).toHaveCount(5);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const total = store.browsedPlaylist.rows.reduce((sum, row) => sum + store.library.get(row.path).duration_secs, 0);
    store.catalog.lists.find(list => list.id === "night").duration = { secs: total * 0.9, unanalyzed: 0 };
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
    window.__uiFixture.setReply("player_state", { ...store.player, phase: "playing", now_playing: store.browsedPlaylist.rows[1].path });
    window.__uiFixture.setReply("queue_state", { ...store.queue, transition_in_secs: 30 });
  });
  await expect(queue.locator(".remaining-time")).toHaveText("~7:42");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("queue_state", { ...store.queue, transition_in_secs: 29 });
  });
  await expect(queue.locator(".remaining-time")).toHaveText("~7:41");
  await queue.locator(".editor-heading button").click();
  await expect(queue.locator(".remaining-time")).toHaveText("~7:41");
});

test("full-list edits use the browsed revision and reload after stale refusal", async ({ page }, testInfo) => {
  await openView(page, "queue");
  const queue = page.locator("section.queue");
  await queue.getByRole("button", { name: "Playlist actions" }).click();
  await queue.getByRole("button", { name: "Show and edit all tracks" }).click();
  await expect(queue.locator(".playlist-row")).toHaveCount(5);
  const initialReads = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_entries").length);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("playlist_entries", { ...store.browsedPlaylist, revision: 5 });
    store.queue = { ...store.queue, source: { playlist_id: "night", generation: 2, revision: 5 }, catalog_revision: 5 };
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.failNext("playlist_command", { code: "stale", message: "stale" });
  });
  await queue.locator(".playlist-row").first().getByRole("button").click();
  await queue.locator(".selection-toolbar").getByRole("button", { name: "Move down" }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  const target = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.target);
  expect(target).toEqual({ playlist_id: "night", generation: 2, revision: 4 });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_entries").length)).toBeGreaterThan(initialReads);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.browsedPlaylist?.revision)).toBe(5);
  await expect(page.getByText("This list changed. Refreshed it for review.")).toBeVisible();
});


test("adding from Library refreshes the open full playlist without changing its source", async ({ page }, testInfo) => {
  // A browsed playlist belongs to the Playlists tab (the Up next tab closes it).
  await openView(page, "playlists");
  const queue = page.locator("section.queue");
  await page.getByRole("button", { name: /^Night set with an intentionally very long name/ }).first().click();
  await expect(queue.locator(".playlist-row")).toHaveCount(5);
  const selectedEntryId = await page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.browsedPlaylist?.rows[0]?.entry_id);
  expect(selectedEntryId).toBeTruthy();
  await queue.locator(".playlist-row").first().getByRole("button").click();
  await expect(queue.locator(".playlist-row").first().getByRole("button")).toHaveAttribute("aria-pressed", "true");
  const initialReads = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_entries").length);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const added = { entry_id: "added-after-browse", path: "/fixture/music/track-1.mp3", title: "Pulse", artist: "DJ Example", status: "pending", reason: null };
    const details = { ...store.browsedPlaylist, revision: 5, total: 6, rows: [...store.browsedPlaylist.rows, added] };
    const queueState = {
      ...store.queue,
      source: { ...store.queue.source, revision: 5 },
      playlist: { ...store.queue.playlist, revision: 5, total: 6, rows: [...store.queue.playlist.rows, added] },
    };
    window.__uiFixture.setReply("playlist_entries", details);
    window.__uiFixture.setReply("queue_state", queueState);
  });
  await openView(page, "library");
  await page.locator("section.library li.row").first().getByRole("button", { name: /Add Pulse to Night set/ }).click();
  await openView(page, "playlists");
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_entries").length)).toBeGreaterThan(initialReads);
  await expect(queue.locator(".playlist-row")).toHaveCount(6);
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.browsedPlaylist?.rows[0]?.entry_id)).toBe(selectedEntryId);
  const request = await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request);
  expect(request.target).toMatchObject({ playlist_id: "night", generation: 2 });
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.queue?.source?.playlist_id)).toBe("night");
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.browsedPlaylist?.rows.some((row) => row.entry_id === "added-after-browse"))).toBe(true);
});

test("a prepared playlist enables both next controls without a normal reservation", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.player = { ...store.player, phase: "starting", now_playing: null, playback_started_frames: null };
    window.__uiFixture.setReply("player_state", store.player);
    window.__uiFixture.setReply("skip_next", null);
  });
  const next = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: "Next track", exact: true });
  await expect(next).toBeDisabled();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.player = { ...store.player, phase: "playing", now_playing: "/fixture/music/track-3.mp3", position_secs: 12, duration_secs: 274, playback_started_frames: 48000 };
    window.__uiFixture.setReply("player_state", store.player);
  });
  await expect(next).toBeEnabled();
  await next.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(c => c.command === "skip_next").length)).toBe(1);
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-playlist-next-ready.jpg`), quality: 70, fullPage: true, animations: "disabled" });

  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, playlist: { ...store.queue.playlist, rows: store.queue.playlist.rows.map(row => ({ ...row, status: "preparing" })) } };
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await expect(next).toBeDisabled();
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.skipNextPending)).toBeNull();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, playlist: { ...store.queue.playlist, rows: store.queue.playlist.rows.map((row, i) => ({ ...row, status: i === 0 ? "prepared" : "pending" })) } };
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await openView(page, "flags");
  const miniNext = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: "Next track", exact: true });
  await expect(miniNext).toBeVisible();
  await expect(miniNext).toBeEnabled();
  await miniNext.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(c => c.command === "skip_next").length)).toBe(2);
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-playlist-next-edit-mode.jpg`), quality: 70, fullPage: true, animations: "disabled" });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("player_state", {
      ...store.player,
      phase: "playing",
      now_playing: "/fixture/music/track-3.mp3",
      history_revision: (store.player?.history_revision ?? 0) + 1,
      playback_started_frames: (store.player?.playback_started_frames ?? 0) + 48000,
    });
  });
  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.skipNextPending)).toBeNull();
  await expect(miniNext).toBeEnabled();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.labelingMode = true;
    await store.doLabelAndSkip(null);
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(c => c.command === "skip_next").length)).toBe(3);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = { ...store.queue, playlist: { ...store.queue.playlist, rows: [], ended: true } };
    window.__uiFixture.setReply("queue_state", store.queue);
  });
  await expect(miniNext).toBeDisabled();
  await openView(page, "library");
  await expect(next).toBeDisabled();
});

test("enabled button roles show hover feedback without changing disabled controls", async ({ page }, testInfo) => {
  async function styles(button) {
    return button.evaluate((element) => {
      const computed = getComputedStyle(element);
      return {
        background: computed.backgroundColor,
        border: computed.borderColor,
        color: computed.color,
        filter: computed.filter,
      };
    });
  }

  async function expectHoverFeedback(button) {
    await expect(button).toBeEnabled();
    const before = await styles(button);
    await button.hover();
    expect(await styles(button)).not.toEqual(before);
  }

  await expectHoverFeedback(page.locator(".library .sort"));
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-button-hover.jpg`), quality: 70, fullPage: true, animations: "disabled" });

  const menuButton = page.getByRole("button", { name: "menu" });
  await menuButton.click();
  await expectHoverFeedback(page.getByRole("button", { name: "Rescan" }));
  await menuButton.click();

  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const player = {
      ...store.player,
      phase: "playing",
      now_playing: "/fixture/music/track-1.mp3",
      playback_started_frames: 48000,
      last_transition: {
        from: "/fixture/music/track-1.mp3",
        to: "/fixture/music/track-2.mp3",
        automatic: true,
        seconds_ago: 1,
      },
    };
    store.player = player;
    window.__uiFixture.setReply("player_state", player);
  });
  await expectHoverFeedback(page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: /Pause|Resume|Start/ }));
  const flag = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: /This transition is wrong/ });
  const flagIdle = await styles(flag);
  await expectHoverFeedback(flag);
  const flagHover = await styles(flag);
  expect(flagHover.background).not.toBe(flagIdle.background);
  expect(flagHover.color).not.toBe(flagIdle.color);
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-flag-hover.jpg`), quality: 70, fullPage: true, animations: "disabled" });

  await openView(page, "flags");
  const compactPrimary = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: /Pause|Resume|Start/ });
  await expectHoverFeedback(compactPrimary);

  const disabledNext = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: "Next track", exact: true });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const player = { ...store.player, playback_started_frames: null };
    store.player = player;
    window.__uiFixture.setReply("player_state", player);
  });
  await expect(disabledNext).toBeDisabled();
  const disabledBefore = await styles(disabledNext);
  await disabledNext.hover({ force: true });
  expect(await disabledNext.evaluate((element) => element.matches(":hover"))).toBe(true);
  expect(await styles(disabledNext)).toEqual(disabledBefore);
});


test("next stays disabled across stale prepared snapshots and history edits until playback advances", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const player = {
      ...store.player,
      phase: "playing",
      now_playing: "/fixture/music/track-1.mp3",
      position_secs: 12,
      duration_secs: 240,
      history_revision: 41,
      playback_started_frames: 48000,
    };
    store.player = player;
    store.labelingMode = true;
    window.__uiFixture.setReply("player_state", player);
    window.__uiFixture.setReply("queue_state", store.queue);
    window.__uiFixture.setReply("skip_next", null);
    window.__uiFixture.delayNext("skip_next");
  });

  const transportNext = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: "Next track", exact: true });
  await expect(transportNext).toBeEnabled();
  const look = (button) => button.evaluate((element) => { const c = getComputedStyle(element); return { background: c.backgroundColor, color: c.color, border: c.borderColor, opacity: c.opacity }; });
  const transportDefault = (await look(transportNext)).background;
  await transportNext.hover();
  const transportHover = await look(transportNext);
  expect(transportHover.background).not.toBe(transportDefault);
  const skipCallsBefore = await page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "skip_next").length);
  await transportNext.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "skip_next").length)).toBe(skipCallsBefore + 1);
  await expect(transportNext).toBeDisabled();
  const transportDisabled = await look(transportNext);
  // In the light theme the disabled and hover fills coincide; the disabled look differs by text or border.
  expect({ ...transportDisabled, opacity: null }).not.toEqual({ ...transportHover, opacity: null });
  expect(transportDisabled.opacity).toBe("1");

  await page.keyboard.press("Space");
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "skip_next").length)).toBe(skipCallsBefore + 1);

  await openView(page, "flags");
  const miniNext = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: "Next track", exact: true });
  await expect(miniNext).toBeVisible();
  await expect(miniNext).toBeDisabled();

  await page.evaluate(() => window.__uiFixture.resolve("skip_next", null));
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "queue_state").length)).toBeGreaterThan(0);
  await expect(miniNext).toBeDisabled();
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-next-pending.jpg`), quality: 70, fullPage: true, animations: "disabled" });

  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("player_state", { ...store.player, history_revision: 42 });
  });
  await expect(miniNext).toBeDisabled();
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const transitioned = { ...store.player, playback_started_frames: 96000 };
    window.__uiFixture.setReply("player_state", transitioned);
  });
  await expect(miniNext).toBeEnabled();
  const miniDefault = await miniNext.evaluate((button) => getComputedStyle(button).backgroundColor);
  await miniNext.hover();
  const miniHover = await miniNext.evaluate((button) => getComputedStyle(button).backgroundColor);
  expect(miniHover).not.toBe(miniDefault);
  await openView(page, "library");
  await expect(transportNext).toBeEnabled();
});

test("a played track is added to Favorites from the History context menu", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6, { timeout: 15000 });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const first = store.libraryList[0];
    store.player = { ...store.player, phase: "playing", now_playing: first.path, playback_started_frames: 48000 };
    store.catalog = { ...store.catalog, favorite_hashes: [] };
    store.playHistory = { log: [], log_total: 0, tracks: [{ ...first, track_hash: first.content_hash, count: 1, last_played_ms: 1767225600000, missing: false }] };
    window.__uiFixture.setReply("player_state", store.player);
    window.__uiFixture.setReply("playlist_catalog", store.catalog);
    window.__uiFixture.setReply("list_play_history", store.playHistory);
  });
  await openView(page, "history");
  const row = page.locator("section.history li.row").first();
  await expect(row).toBeVisible();
  await row.click({ button: "right" });
  const item = page.getByRole("menuitemcheckbox", { name: "Favorites", exact: true });
  await expect(item).toHaveAttribute("aria-checked", "false");
  await item.click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").length)).toBe(1);
  expect(await page.evaluate(() => window.__uiFixture.calls.find((call) => call.command === "playlist_command").args.request.action)).toEqual({
    kind: "set_favorite", track: { path: "/fixture/music/track-1.mp3", expected_hash: "1".repeat(64) }, favorite: true,
  });
  await expect(page.getByRole("menu")).toHaveCount(0);
});

test("history track menu adds that track to the current destination", async ({ page }, testInfo) => {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const [pulse, other] = store.libraryList;
    store.library = new Map(store.library).set(other.path, { ...other, analyzed: true, is_funkot: false });
    store.allowNonFunkot = false;
    store.playHistory = {
      log: [{ at_ms: 1767225600000, track_hash: pulse.content_hash, path: pulse.path, title: pulse.title, artist: pulse.artist, missing: false }],
      log_total: 1,
      tracks: [pulse, other].map((row, i) => ({ ...row, track_hash: row.content_hash, count: i + 1, last_played_ms: 1767225600000, missing: false })),
    };
    window.__uiFixture.setReply("list_play_history", store.playHistory);
    window.__uiFixture.setReply("playlist_command", { created_id: null, undo_id: null, added: 1, rejected: 0, skipped: 0 });
  });
  await openView(page, "history");
  const history = page.locator("section.history");
  const appends = () => page.evaluate(() => window.__uiFixture.calls.filter((call) => call.command === "playlist_command").map((call) => call.args.request.action));

  const { otherTitle, destination } = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    return { otherTitle: store.libraryList[1].title, destination: store.destinationLabel };
  });
  const addItem = page.getByRole("menuitem", { name: `Add to ${destination}` });
  await history.locator("li.row").filter({ hasText: otherTitle }).click({ button: "right" });
  await expect(addItem).toBeDisabled();
  await page.keyboard.press("Escape");

  await history.locator("li.row").filter({ hasText: "Pulse" }).click({ button: "right" });
  await addItem.click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect.poll(appends).toEqual([
    { kind: "append", tracks: [{ path: "/fixture/music/track-1.mp3", expected_hash: "1".repeat(64) }], mode: "single" },
  ]);

  await history.getByRole("tab", { name: "In order" }).click();
  await history.locator("li.row").filter({ hasText: "Pulse" }).click({ button: "right" });
  await expect(addItem).toBeEnabled();
  await page.screenshot({ path: testInfo.outputPath(`${testInfo.project.name}-history-menu-add.png`), fullPage: false });
  await addItem.click();
  await expect.poll(async () => (await appends()).length).toBe(2);
});

test("playlist names show their on-air length, marked as a floor while tracks are unanalyzed", async ({ page }, testInfo) => {
  const host = page.locator(testInfo.project.name === "narrow" ? "section.library" : "section.queue");
  await openView(page, testInfo.project.name === "narrow" ? "library" : "queue");
  await expect(host.locator(".source .duration")).toHaveText("1:02:34");
  await expect(host.locator(".source .duration")).toHaveAttribute("title", "Plays for 1:02:34 with transitions");
  await host.locator(".source .choose").click();
  const night = host.locator(".list-row").filter({ hasText: "Night set" });
  await expect(night.locator("small")).toHaveText("2 remaining / 5 total · 1:02:34");
  await expect(host.locator(".list-row").filter({ hasText: "Empty list" }).locator("small")).toHaveText("0 remaining / 0 total");
  const capture = testInfo.outputPath(`${testInfo.project.name}-playlist-duration.jpg`);
  await page.screenshot({ path: capture, quality: 70, fullPage: false, animations: "disabled" });
  await testInfo.attach("playlist-duration", { path: capture, contentType: "image/jpeg" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.catalog = { ...store.catalog, lists: store.catalog.lists.map((list) => list.id === "night" ? { ...list, duration: { secs: 59.6, unanalyzed: 2 } } : list) };
  });
  await expect(night.locator("small")).toHaveText("2 remaining / 5 total · 1:00+ (2 not analyzed)");
  await expect(host.locator(".source .duration")).toHaveAttribute("title", "Plays for at least 1:00; 2 tracks are not analyzed yet");
});

test("Android Back dismisses one layer before returning through visited screens", async ({ page }) => {
  const back = () => page.evaluate(() => window.dispatchEvent(new Event("funkot-back", { cancelable: true })));
  await page.locator(".library .row-open").first().click();
  await expect(page.locator(".track-panel")).toBeVisible();
  expect(await back()).toBe(false);
  await expect(page.locator(".track-panel")).toBeHidden();
  await openView(page, "queue");
  await openView(page, "playlists");
  await page.locator(".open-list").filter({ hasText: "Night set" }).click();
  const menu = page.getByRole("button", { name: "Playlist actions" });
  await menu.click();
  expect(await back()).toBe(false);
  await expect(menu).toHaveAttribute("aria-expanded", "false");
  expect(await back()).toBe(false);
  await expect(menu).toBeHidden();
  await expect(page.locator(".open-list").first()).toBeVisible();
  expect(await back()).toBe(false);
  await expect(page.getByRole("tab", { name: "Up next" })).toHaveAttribute("aria-selected", "true");
  expect(await back()).toBe(false);
  await expect(page.locator(".library .row-open").first()).toBeVisible();
  expect(await back()).toBe(true);
});

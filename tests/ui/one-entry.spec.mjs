// #200: the One Entry Liner search, the track panel and the tag editor, on the product UI.
import { test, expect } from "@playwright/test";

const SEARCH = "Search by year, tag or text";

/** Richer tags than the base fixture: near spellings, two years, and enough tags for 9+ conditions. */
async function richTags(page) {
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const tag = (value, origin = "manual") => ({ key: `tag:${value.normalize("NFC").replace(/[A-Z]/g, (c) => c.toLowerCase())}`, kind: "tag", value, origin });
    const year = (value) => ({ key: `year:${value}`, kind: "year", value: String(value), origin: "embedded" });
    const extra = ["Peak", "Warm up", "Vocal", "Instrumental", "Rare", "Live"].map((v) => tag(v));
    const plan = [
      [year(2015), tag("コール"), tag("日本人トラックメーカー"), ...extra],
      [year(2024), tag("Funkot", "embedded"), tag("Late night"), tag("Festival closing set with a long tag")],
      [year(2016), tag("コーラス"), tag("Funkot", "embedded")],
      [year(2024), tag("Funkot", "embedded"), tag("Late night")],
      [tag("コール"), tag("Funkot", "embedded")],
      [],
    ];
    const tracks = {};
    store.libraryList.forEach((row, i) => {
      const effective = plan[i] ?? [];
      const y = effective.find((t) => t.kind === "year");
      tracks[row.path] = {
        content_hash: row.content_hash, effective,
        manual: { year: { mode: "auto" }, manual_additions: effective.filter((t) => t.origin === "manual").map((t) => t.value), suppressed_auto_tags: i === 4 ? ["Old genre"] : [] },
        auto_year: y ? Number(y.value) : null, year_status: y ? "resolved" : "missing", metadata_status: "ready",
        candidates: i === 5 ? [{ semantic: "recording_date", raw_key: "TDRC", raw_value: "2019-05-01" }] : [], diagnostics: [],
      };
    });
    store.trackTags = { revision: "rich-1", ready: true, store_status: "ready", tracks };
    window.__uiFixture.setReply("list_track_tags", store.trackTags);
  });
}

/** Text that cannot be read: cut by an overflow box or the viewport, or covered on its own surface. */
async function clippedText(page, scope) {
  return page.evaluate((scope) => {
    // Designed truncation with the full text elsewhere: row title and artist, the row tag summary,
    // and the toolbar's compact destination (its title attribute and the panel show it in full).
    const ALLOW = ".title-text, .artist, .tag-summary, .sr-only, .toolbar .dest .choose";
    const out = [];
    const vw = document.documentElement.clientWidth, vh = window.innerHeight;
    for (const root of document.querySelectorAll(scope)) {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        const text = n.textContent.trim();
        const el = n.parentElement;
        if (!text || !el || el.closest(ALLOW) || el.closest("details:not([open])") && !el.closest("summary")) continue;
        const cs = getComputedStyle(el);
        if (cs.visibility === "hidden" || !el.getClientRects().length || el.getBoundingClientRect().width <= 1) continue;
        const range = document.createRange(); range.selectNodeContents(n);
        const rects = [...range.getClientRects()].filter((r) => r.width > 0.5 && r.height > 0.5);
        let why = "";
        for (const r of rects) {
          if (r.right > vw + 1 || r.left < -1) { why = "viewport"; break; }
          // Past the first scroller on an axis, text out of a box is scrolled away, not cut.
          let scrollX = false, scrollY = false;
          for (let a = el; a && a !== document.documentElement; a = a.parentElement) {
            const s = getComputedStyle(a);
            if (s.overflowX === "visible" && s.overflowY === "visible" && s.textOverflow !== "ellipsis") continue;
            const b = a.getBoundingClientRect(), left = b.left + a.clientLeft, right = left + a.clientWidth;
            const top = b.top + a.clientTop, bottom = top + a.clientHeight;
            if (!scrollX && s.overflowX !== "visible" && s.overflowX !== "auto" && s.overflowX !== "scroll" && (r.right > right + 1 || r.left < left - 1)) { why = `x in ${a.tagName}.${a.className}`; break; }
            if (!scrollY && (s.overflowY === "hidden" || s.overflowY === "clip") && (r.bottom > bottom + 1 || r.top < top - 1)) { why = `y in ${a.tagName}.${a.className}`; break; }
            scrollX ||= s.overflowX === "auto" || s.overflowX === "scroll";
            scrollY ||= s.overflowY === "auto" || s.overflowY === "scroll";
          }
          if (why) break;
          // Covered: only text in view of every scroller, and not by a sticky part of its own scroller.
          const scrollers = [];
          for (let a = el.parentElement; a; a = a.parentElement) { const oy = getComputedStyle(a).overflowY; if (oy === "auto" || oy === "scroll") scrollers.push(a); }
          const inView = scrollers.every((a) => { const b = a.getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1; }) && r.top >= 0 && r.bottom <= vh;
          if (!inView) continue;
          const hit = document.elementFromPoint(Math.min(vw - 1, r.left + r.width / 2), Math.min(vh - 1, r.top + r.height / 2));
          if (hit && hit !== el && !el.contains(hit) && !hit.contains(el) && !(hit.closest("[role=listbox]") && !el.closest("[role=listbox]")) && !hit.closest('[style*="sticky"]') && getComputedStyle(hit.closest(".toolbar") ?? hit).position !== "sticky") { why = `covered by ${hit.tagName}.${hit.className}`; break; }
        }
        if (why) out.push({ text: text.slice(0, 40), where: `${el.tagName}.${el.className}`, why });
      }
    }
    return out;
  }, scope);
}

/** Every enabled control in `scope` can be scrolled to and is on top where it is drawn. */
async function unreachable(page, scope) {
  const out = [];
  for (const control of await page.locator(scope).locator("button:enabled, input:enabled, [role=option]").all()) {
    if (!(await control.isVisible())) continue;
    await control.scrollIntoViewIfNeeded();
    const hit = await control.evaluate((e) => {
      const b = e.getBoundingClientRect();
      const x = Math.min(Math.max(b.left + b.width / 2, 1), innerWidth - 1), y = Math.min(Math.max(b.top + b.height / 2, 1), innerHeight - 1);
      const top = document.elementFromPoint(x, y);
      return b.right <= document.documentElement.clientWidth + 1 && !!top && (top === e || e.contains(top) || top.closest("label")?.contains(e)) ? "" : `${e.getAttribute("aria-label") || e.textContent.trim()} under ${top?.className}`;
    });
    if (hit) out.push(hit);
  }
  return out;
}

async function open(page, testInfo) {
  await page.goto("/tests/ui/");
  await expect(page.locator("section.library li.row")).toHaveCount(6, { timeout: 15000 });
  if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Library" }).click();
  await richTags(page);
  return page.locator("section.library");
}

async function capture(page, testInfo, name) {
  await page.mouse.move(0, 0);
  const path = testInfo.outputPath(`${testInfo.project.name}-${name}.jpg`);
  await page.screenshot({ path, quality: 70, animations: "disabled", caret: "hide" });
  await testInfo.attach(name, { path, contentType: "image/jpeg" });
}

test("one entry: options, years OR, pause, 9+ conditions and zero-result fixes", async ({ page }, testInfo) => {
  const library = await open(page, testInfo);
  const entry = library.getByRole("combobox", { name: SEARCH });
  const rows = library.locator("li.row");
  const options = library.getByRole("listbox", { name: "Search options" });

  // Digits offer years and the text; a near spelling is listed as its own tag, never merged.
  await entry.fill("201");
  await expect(options.getByRole("option", { name: /^Year 2015/ })).toBeVisible();
  await expect(options.getByRole("option", { name: /^Year 2016/ })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(1);
  await entry.fill("2016");
  await expect(options.getByRole("option", { name: /^Year 2016, .*2 if added/ })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(2); // years join with OR
  await entry.fill("コー");
  await expect(options.getByRole("option", { name: /^Tag コール/ })).toBeVisible();
  await expect(options.getByRole("option", { name: /^Tag コーラス/ })).toBeVisible();
  await entry.press("Escape");
  await entry.fill("");

  // Pausing keeps the value and the place; the count follows.
  await library.getByRole("button", { name: /^Conditions 2/ }).click();
  const sheet = library.locator("#search-sheet");
  const order = () => sheet.locator("li.condition .value").allInnerTexts();
  const before = await order();
  await sheet.getByRole("button", { name: /^Pause 2015/ }).click();
  await expect(rows).toHaveCount(1);
  expect((await order()).map((v) => v.replace(/Paused$/, "").trim())).toEqual(before);
  await expect(sheet.locator('[data-feedback="sheet"]')).toContainText("Paused 2015; it stays in the list. 1 track.");
  await expect(library.getByRole("button", { name: /^Conditions 2 · 1 paused/ })).toBeVisible();
  await sheet.getByRole("button", { name: /^Resume 2015/ }).click();
  await expect(rows).toHaveCount(2);

  // "No production year" is an extra AND, so with years it gives nothing; the fixes keep the conditions.
  await sheet.getByRole("checkbox", { name: /Only tracks without a production year/ }).check();
  await expect(rows).toHaveCount(0);
  const zero = library.locator(".zero");
  await expect(zero).toContainText("cannot match 2015・2016");
  await expect(zero.getByRole("button", { name: /^Pause the 2 years/ })).toBeVisible();
  await capture(page, testInfo, "zero-unset");
  await zero.getByRole("button", { name: /^Pause No production year/ }).click();
  await expect(rows).toHaveCount(2);

  // Nine and more conditions: the line stays short, the sheet lists all of them with their controls.
  await sheet.getByRole("button", { name: "Remove all", exact: true }).click();
  for (const value of ["Peak", "Warm up", "Vocal", "Instrumental", "Rare", "Live", "コール", "日本人トラックメーカー"]) {
    await entry.fill(value);
    await expect(options.getByRole("option", { name: new RegExp(`^Tag ${value}`) })).toBeVisible();
    await page.keyboard.press("Enter");
  }
  await entry.fill("2015");
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(1);
  await expect(library.locator(".line .more:visible")).toHaveText(/^\+\d+ more$/);
  await library.getByRole("button", { name: /^Conditions 9/ }).click();
  await expect(sheet.locator("li.condition")).toHaveCount(9);
  expect(await unreachable(page, "#search-sheet")).toEqual([]);
  await capture(page, testInfo, "nine-conditions");
  // "any" is offered as a fix when "all" gives nothing.
  await sheet.getByRole("button", { name: /^Remove 2015/ }).click();
  await entry.fill("2016");
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(0);
  await zero.getByRole("button", { name: /^Match any one/ }).click();
  await expect(rows).toHaveCount(3);
  await expect(sheet.getByRole("radio", { name: /Match any one/ })).toBeChecked();
  // Undo puts the whole query back.
  await sheet.getByRole("button", { name: "Remove all", exact: true }).click();
  await expect(sheet).toHaveCount(0);
  await expect(entry).toBeFocused();
  await expect(rows).toHaveCount(6);
  await library.locator('[data-feedback="query"]').getByRole("button", { name: "Undo", exact: true }).click();
  await expect(library.getByRole("button", { name: /^Conditions 9 · any/ })).toBeVisible();
});

test("track panel: detail, width, feedback near the row, return to the same row", async ({ page }, testInfo) => {
  const library = await open(page, testInfo);
  const panel = page.locator("aside.track-panel");
  await library.getByRole("button", { name: /^Dawn/ }).click();
  await expect(panel.getByRole("heading", { name: "Dawn", level: 2 })).toBeFocused();
  await expect(panel.getByText("Adding to:")).toBeVisible();
  await expect(panel.locator(".facts").first()).toContainText("2016");
  await panel.getByRole("button", { name: /^Add to Night set/ }).click();
  await expect(panel.locator('[data-feedback="detail"]')).toContainText("To Night set with an intentionally very long name:");
  await panel.getByRole("button", { name: "Search by コーラス", exact: true }).click();
  await expect(panel.locator('[data-feedback="detail"]')).toContainText("Added コーラス. 1 track.");
  if (testInfo.project.name === "desktop") {
    const split = page.getByRole("separator", { name: "Resize the track panel" });
    await expect(split).toHaveAttribute("aria-valuenow", "384");
    await split.focus();
    await page.keyboard.press("ArrowLeft");
    await expect(split).toHaveAttribute("aria-valuenow", "400");
    await page.keyboard.press("Shift+ArrowRight");
    await expect(split).toHaveAttribute("aria-valuenow", "336");
    await page.keyboard.press("Home");
    await expect(split).toHaveAttribute("aria-valuenow", "320");
    await page.keyboard.press("End");
    const max = Number(await split.getAttribute("aria-valuemax"));
    await expect(split).toHaveAttribute("aria-valuenow", String(max));
    // The list column keeps its 640px minimum, less the split gap and the library's right gutter.
    expect((await library.boundingBox()).width).toBeGreaterThanOrEqual(640 - 40);
    const box = await split.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + 200);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + 300, box.y + 200, { steps: 4 });
    await page.mouse.up();
    expect(Number(await split.getAttribute("aria-valuenow"))).toBeLessThan(max);
    await split.focus();
    await page.keyboard.press("Enter");
    await expect(split).toHaveAttribute("aria-valuenow", "384");
    expect(Math.round((await panel.boundingBox()).width)).toBe(384);
    // The list stays usable next to the panel.
    await expect(library.locator("li.row.current")).toHaveCount(1);
  } else {
    // Narrow: the panel takes the whole width and the list keeps its scroll position underneath.
    const width = (await panel.boundingBox()).width;
    expect(width).toBeGreaterThan(380);
    await expect(page.getByRole("separator")).toBeHidden();
  }
  await capture(page, testInfo, "detail-panel");
  await panel.getByRole("button", { name: /^Back to the list of 1 track/ }).click();
  await expect(panel).toHaveCount(0);
  await expect(library.getByRole("button", { name: /^Dawn/ })).toBeFocused();
  // The add result is drawn next to its row: the + turns into a check and the row says where the track landed.
  const remaining = await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const playlist = store.queue.playlist;
    const rows = [...playlist.rows, { entry_id: "added-dawn", path: "/fixture/music/track-3.mp3", title: "Dawn", artist: "A", status: "pending", reason: null }];
    window.__uiFixture.setReply("queue_state", { ...store.queue, playlist: { ...playlist, rows, total: rows.length } });
    return playlist.rows.filter((row) => ["pending", "preparing", "prepared"].includes(row.status)).length;
  });
  const row = library.locator("li.row").first();
  await row.getByRole("button", { name: /^Add Dawn to Night set/ }).click();
  await expect(row.locator('[data-feedback="row"]')).toContainText(`✓ No. ${remaining + 1} in Night set`);
  await expect(row.locator("button.add path")).toHaveAttribute("d", /^M9\.5 16\.2/);
});

test("tag editor: existing tags first, explicit new tag, batch diff, frozen targets", async ({ page }, testInfo) => {
  const library = await open(page, testInfo);
  const panel = page.locator("aside.track-panel");
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    window.__uiFixture.setReply("update_track_tags", { snapshot: store.trackTags, changed: 2, no_op: 0 });
  });
  await library.getByRole("button", { name: "Select several tracks", exact: true }).click();
  await library.getByRole("checkbox", { name: "Select Dawn", exact: true }).check();
  await library.getByRole("checkbox", { name: "Select Afterglow", exact: true }).check();
  await library.getByRole("button", { name: "Edit visible selected (2)", exact: true }).click();
  await expect(panel.getByText(/^Editing these 2 tracks/)).toBeVisible();
  // Frozen: changing the selection behind the editor does not change its targets.
  if (testInfo.project.name === "desktop") await library.getByRole("checkbox", { name: "Select Pulse", exact: true }).check();
  const field = panel.getByRole("combobox", { name: "Find or create a tag" });
  // B: an incomplete word picks the existing tag; it never creates "コー".
  await field.fill("コー");
  const list = panel.getByRole("listbox", { name: "Tags" });
  await expect(list.getByRole("option").first()).toHaveText(/^コール/);
  await expect(list.getByRole("option").last()).toHaveText(/^Create a new tag “コー”/);
  await page.keyboard.press("Enter");
  await expect(panel.locator(".diff")).toContainText("+ コール (2 tracks)");
  // A new tag is made only when chosen.
  await field.fill("Sunrise");
  await expect(list.getByRole("option")).toHaveCount(1);
  await list.getByRole("option", { name: /Create a new tag “Sunrise”/ }).click();
  await expect(panel.locator(".diff")).toContainText("+ Sunrise (2 tracks)");
  // Typed but not chosen text is never saved.
  await field.fill("Leftover");
  // Mixed tags: on one of two tracks.
  await panel.getByRole("button", { name: "Remove Late night from all 2", exact: true }).click();
  await expect(panel.locator(".diff")).toContainText("− Late night");
  await panel.getByRole("radio", { name: "Set year", exact: true }).check();
  await panel.getByRole("textbox", { name: "Set year", exact: true }).fill("2017");
  await expect(panel.locator(".diff")).toContainText("Year: Mixed → 2017");
  expect(await unreachable(page, "aside.track-panel")).toEqual([]);
  await capture(page, testInfo, "editor-batch");
  await panel.getByRole("button", { name: "Save 4 changes", exact: true }).click();
  await expect(panel).toHaveCount(0);
  const request = await page.evaluate(() => window.__uiFixture.calls.filter((c) => c.command === "update_track_tags").at(-1).args.request);
  expect(request.targets.map((t) => t.path)).toEqual(["/fixture/music/track-3.mp3", "/fixture/music/track-4.mp3"]);
  expect(request.patch).toEqual({ year_change: { mode: "set", value: 2017 }, add: ["コール", "Sunrise"], remove: ["Late night"] });
  await expect(library.locator('[data-feedback="selection"]')).toContainText("Saved the tags of 2 tracks.");

  // Only an attached tag matches: Enter takes nothing and says how to create one.
  await library.getByRole("button", { name: "Select several tracks", exact: true }).click();
  await library.getByRole("button", { name: /^Last train/ }).click();
  await panel.getByRole("button", { name: "Edit tags and year", exact: true }).click();
  await field.fill("Fun");
  await page.keyboard.press("Enter");
  await expect(panel.locator(".diff")).toContainText("+ Funkot");
  await panel.getByRole("button", { name: "Use 2019 TDRC" }).click();
  await expect(panel.locator(".diff")).toContainText("Year: Unset → 2019");
  await page.keyboard.press("Escape");
  await expect(panel.locator('[data-feedback="detail"]')).toContainText("Closed without saving.");
  await expect(panel.getByRole("button", { name: "Edit tags and year", exact: true })).toBeFocused();
});

for (const locale of ["en", "ja"]) {
  test(`200% text keeps every changed surface readable (${locale})`, async ({ page }, testInfo) => {
    const library = await open(page, testInfo);
    await page.evaluate(async (locale) => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale(locale), locale);
    // WebView text zoom scales every font size. The tokens are rem-based, but body text is 16px, so
    // the body is set to 1rem as well; a root change alone would leave inherited text at 16px.
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; document.body.style.fontSize = "1rem"; });
    expect(await page.evaluate(() => parseFloat(getComputedStyle(document.querySelector(".library .line, .library .toolbar")).fontSize))).toBe(32);
    const panel = page.locator("aside.track-panel");
    const entry = library.getByRole("combobox");
    const scope = "section.library, aside.track-panel";
    const states = {};
    await entry.fill("コー");
    states.options = await clippedText(page, scope);
    await page.keyboard.press("Enter");
    await entry.fill("2015");
    await page.keyboard.press("Enter");
    await entry.fill("2016");
    await page.keyboard.press("Enter");
    states.line = await clippedText(page, scope);
    await library.locator(".line .logic").click();
    await library.locator("#search-sheet input[type=checkbox]").check();
    states.sheetZero = await clippedText(page, scope);
    expect(await unreachable(page, "#search-sheet")).toEqual([]);
    await capture(page, testInfo, `${locale}-200-sheet`);
    await library.locator(".line .icon-button").last().click();
    await library.locator("li.row .row-open").nth(1).click();
    states.detail = await clippedText(page, scope);
    expect(await unreachable(page, "aside.track-panel")).toEqual([]);
    await capture(page, testInfo, `${locale}-200-detail`);
    await panel.locator(".edit").click();
    await panel.locator("input[role=combobox]").fill("コー");
    states.editor = await clippedText(page, scope);
    expect(await unreachable(page, "aside.track-panel")).toEqual([]);
    await capture(page, testInfo, `${locale}-200-editor`);
    expect(states).toEqual({ options: [], line: [], sheetZero: [], detail: [], editor: [] });
  });
}

test("rows mark another file with the same name and copies of the same content", async ({ page }, testInfo) => {
  const library = await open(page, testInfo);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    const pulse = store.libraryList.find((row) => row.title === "Pulse");
    const dawn = store.libraryList.find((row) => row.title === "Dawn");
    const next = new Map(store.library);
    next.set("/fixture/music/pulse.flac", { ...pulse, path: "/fixture/music/pulse.flac", content_hash: "f".repeat(64) });
    next.set("/fixture/copies/dawn.mp3", { ...dawn, path: "/fixture/copies/dawn.mp3", title: "Dawn (copy)" });
    store.library = next;
  });
  await expect(library.locator("li.row").filter({ hasText: "FLAC · 2 with this name" })).toHaveCount(1);
  await expect(library.locator("li.row").filter({ hasText: "MP3 · 2 with this name" })).toHaveCount(1);
  await expect(library.locator("li.row").filter({ hasText: "2 identical copies" })).toHaveCount(2);
});

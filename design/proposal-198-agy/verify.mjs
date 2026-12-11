// Automated verification suite for Issue #198 ("Overprint Two-Plate" / agy).
// Usage: node verify.mjs [path-to-playwright]
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);
const pwPath = process.argv[2] || path.resolve(process.cwd(), "../../node_modules/playwright");
const fallbackPw = "C:/Users/flame/work/funkot-player/node_modules/playwright";
const { chromium } = require(fs.existsSync(pwPath) ? pwPath : fallbackPw);

const dir = path.dirname(new URL(import.meta.url).pathname).replace(/^\/([A-Za-z]:)/, "$1");
const baseUrl = pathToFileURL(path.join(dir, "index.html")).href;

const results = [];
function assert(name, cond, detail = "") {
  results.push({ name, ok: Boolean(cond), detail: String(detail) });
  if (!cond) {
    console.error(`FAIL: ${name}${detail ? " — " + detail : ""}`);
  } else {
    console.log(`PASS: ${name}${detail ? " (" + detail + ")" : ""}`);
  }
}

async function openContext(browser, opts = {}) {
  const ctx = await browser.newContext(opts);
  await ctx.route("https://fonts.**/*", (route) => route.abort());
  const page = await ctx.newPage();
  return { ctx, page };
}

async function checkA11yAndOverflow(page, label, { minTouch = 0 } = {}) {
  const info = await page.evaluate((minTouchPx) => {
    const hOverflow = document.documentElement.scrollWidth > document.documentElement.clientWidth + 1;
    const dlg = document.querySelector("#tagEditorDialog");
    const rootScope = dlg?.open ? dlg : document;
    const controls = [...rootScope.querySelectorAll("button, input, select, a, summary")].filter((el) => {
      if (el.closest("#demo")) return false;
      const st = getComputedStyle(el);
      if (st.display === "none" || st.visibility === "hidden") return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    });
    const unnamed = [];
    const smallTargets = [];
    for (const el of controls) {
      const name =
        el.getAttribute("aria-label") ||
        el.getAttribute("title") ||
        el.getAttribute("placeholder") ||
        (el.id && document.querySelector(`label[for="${el.id}"]`)?.textContent) ||
        el.textContent;
      if (!name || !name.trim()) {
        unnamed.push(el.outerHTML.slice(0, 80));
      }
      if (minTouchPx > 0) {
        const r = el.getBoundingClientRect();
        // Exclude hidden/clipped visual-only or inline small text links unless interactive control
        if (r.height < minTouchPx - 0.5 && r.width < minTouchPx - 0.5) {
          smallTargets.push({ text: (name || "").trim().slice(0, 30), w: Math.round(r.width), h: Math.round(r.height) });
        } else if (r.height < minTouchPx - 0.5) {
          smallTargets.push({ text: (name || "").trim().slice(0, 30), w: Math.round(r.width), h: Math.round(r.height) });
        }
      }
    }
    return {
      hOverflow,
      scrollWidth: document.documentElement.scrollWidth,
      clientWidth: document.documentElement.clientWidth,
      unnamed,
      smallTargets,
    };
  }, minTouch);

  assert(`${label}: no horizontal overflow`, !info.hOverflow, `${info.scrollWidth}/${info.clientWidth}`);
  assert(`${label}: all controls named`, info.unnamed.length === 0, info.unnamed.join("; "));
  if (minTouch > 0) {
    assert(
      `${label}: touch targets >= ${minTouch}px`,
      info.smallTargets.length === 0,
      JSON.stringify(info.smallTargets.slice(0, 5))
    );
  }
}

async function run() {
  const browser = await chromium.launch();
  try {
    // =========================================================================
    // 1. Desktop End-to-End & Contract Tests (1280x900)
    // =========================================================================
    const { ctx, page } = await openContext(browser, { viewport: { width: 1280, height: 900 } });
    await page.goto(`${baseUrl}?capture=1`, { waitUntil: "domcontentloaded" });

    // 1a. Strict 2-kind data contract check
    const contractCheck = await page.evaluate(() => {
      const idx = window.FKP.tagIndex;
      const kinds = [...new Set(idx.candidates.map((c) => c.kind))];
      const badKeys = idx.candidates.filter((c) => !c.key.startsWith("year:") && !c.key.startsWith("tag:"));
      const pop = idx.candidates.find((c) => c.key === "tag:pop");
      return {
        totalTracks: window.FK.songs.length,
        totalCandidates: idx.candidates.length,
        kinds,
        badKeys: badKeys.length,
        pop,
      };
    });
    assert("Strict 2 kinds only (year & tag)", contractCheck.kinds.length === 2 && contractCheck.kinds.includes("year") && contractCheck.kinds.includes("tag"), contractCheck.kinds.join(","));
    assert("All candidate keys use year: or tag:", contractCheck.badKeys === 0);
    assert("Pop unified into single candidate", contractCheck.pop && contractCheck.pop.count >= 300, `count=${contractCheck.pop?.count}`);

    // 1b. Basic search -> 2015 disambiguation -> 3-condition AND
    await page.click("#finderInput");
    const initSearchInfo = await page.evaluate(() => {
      const bodyText = document.querySelector("#lensBody")?.textContent || "";
      const adv = document.querySelectorAll('#lens [data-act="set-mode"], #lens [data-act="toggle-clause"]').length;
      return {
        hasGenreTab: /ジャンル/.test(bodyText),
        hasCustomTab: /任意/.test(bodyText),
        advControls: adv,
        firstRowTop: document.querySelector(".row")?.getBoundingClientRect().top ?? null,
      };
    });
    assert("Initial search hides genre/custom & advanced controls", !initSearchInfo.hasGenreTab && !initSearchInfo.hasCustomTab && initSearchInfo.advControls === 0);
    assert("Floating search palette keeps list row top stable", initSearchInfo.firstRowTop === 170, `top=${initSearchInfo.firstRowTop}`);

    // Type "2015" -> check disambiguation
    await page.fill("#finderInput", "2015");
    const disambig = await page.evaluate(() => {
      const items = [...document.querySelectorAll("#suggList .sugg")].map((el) => ({
        kind: el.dataset.kind,
        val: el.dataset.val,
        text: el.textContent.replace(/\s+/g, " ").trim(),
      }));
      return {
        hasNote: !!document.querySelector(".disambig-note"),
        items: items.slice(0, 4),
      };
    });
    assert(
      "2015 disambiguation distinguishes year, tag, and text",
      disambig.hasNote &&
        disambig.items[0]?.kind === "year" &&
        disambig.items[1]?.kind === "tag" &&
        disambig.items[2]?.kind === "text",
      JSON.stringify(disambig.items.slice(0, 3).map((x) => x.kind))
    );

    // Verify tag:2015 vs year:2015 match different sets
    await page.click('#suggList .sugg[data-kind="tag"][data-val="2015"]');
    const tag2015Count = await page.evaluate(() => window.FKP.result.length);
    await page.click('.term-rm[data-id]');
    await page.click("#finderInput");
    await page.fill("#finderInput", "2015");
    await page.press("#finderInput", "Enter"); // picks first option: year:2015
    const year2015Count = await page.evaluate(() => window.FKP.result.length);
    assert("year:2015 and tag:2015 filter distinct track sets", tag2015Count !== year2015Count && tag2015Count === 40 && year2015Count > 1000, `tag=${tag2015Count}, year=${year2015Count}`);

    // Type "Pop" -> single unified candidate (and ASCII case-fold check)
    await page.fill("#finderInput", "Pop");
    const popTagRows = await page.locator('#suggList .sugg[data-kind="tag"][data-key="tag:pop"]').count();
    const popTextRows = await page.locator('#suggList .sugg[data-kind="text"][data-val="Pop"]').count();
    assert("Typing Pop produces 1 unified tag candidate + 1 text option (no genre/custom duplicate)", popTagRows === 1 && popTextRows === 1, `tagRows=${popTagRows}, textRows=${popTextRows}`);

    // Finish building 3-condition AND: year:2015 + 日本人トラックメーカー + アニソンremix
    await page.fill("#finderInput", "日本人");
    await page.click('#suggList .sugg[data-key="tag:日本人トラックメーカー"]');
    await page.fill("#finderInput", "anison");
    await page.click('#suggList .sugg[data-key="tag:アニソンremix"]');
    await page.click('#lensFoot [data-act="close-lens"]');

    const threeCondInfo = await page.evaluate(() => {
      const barTop = document.querySelector(".row")?.getBoundingClientRect().top ?? null;
      const sumH = document.querySelector("#summary")?.getBoundingClientRect().height ?? 0;
      const resultsLen = window.FKP.result.length;
      return { barTop, sumH, resultsLen };
    });
    assert("3-condition AND filters to 45 tracks with 1-row summary", threeCondInfo.resultsLen === 45 && threeCondInfo.sumH <= 46, `n=${threeCondInfo.resultsLen}, h=${threeCondInfo.sumH}`);

    // 1c. Open Detail for 放課後シグナル (FLAC) -> check non-crushed list width + Layer 1 + Layer 2
    await page.click('.row[data-id="24830"] .row-main');
    const detailInfo = await page.evaluate(() => {
      const mainW = document.querySelector("#main").getBoundingClientRect().width;
      const drawer = document.querySelector("#detailDrawer");
      const l1Text = [...drawer.querySelectorAll(".detail-sec, .detail-facts")].map((x) => x.textContent).join(" ");
      const twinsText = drawer.querySelector(".twins")?.textContent || "";
      const hasOriginBadgeInL1 = /埋め込み|手動/.test(drawer.querySelector(".detail-tags")?.textContent || "");
      const hasGenreHeading = /ジャンル/.test(drawer.textContent || "");
      return {
        open: !drawer.hidden,
        mainW,
        firstRowTop: document.querySelector(".row")?.getBoundingClientRect().top ?? null,
        hasOriginBadgeInL1,
        hasGenreHeading,
        distinguishesCopyAndTwin: /同一内容のコピー（タグ共有）/.test(twinsText) && /MP3・別ファイル（タグは別管理）/.test(twinsText),
        hasYear: /2015年/.test(l1Text),
      };
    });
    assert("Desktop Detail preserves wide list (>= 800px) & row top", detailInfo.open && detailInfo.mainW >= 800 && detailInfo.firstRowTop === 218, `mainW=${detailInfo.mainW}, top=${detailInfo.firstRowTop}`);
    assert("Detail Layer 1 omits genre heading & permanent origin badges", !detailInfo.hasGenreHeading && !detailInfo.hasOriginBadgeInL1);
    assert("Detail distinguishes identical-hash copy vs MP3 twin", detailInfo.distinguishesCopyAndTwin);

    // Expand Layer 2 <details> -> check Pop origin === 両方 & path & hash
    await page.click("#detailTech summary");
    const techText = await page.locator("#detailTech").textContent();
    assert("Detail Layer 2 reveals Pop origin '両方' & content_hash & path", /Pop.*両方/.test(techText) && /hash-signal-flac-001/.test(techText) && /Music\/Funkot\/2015\/放課後シグナル\.flac/.test(techText));

    // 1d. Open Tag Editor -> test Tab trap, proof diff, Cancel dirty guard, Save, & return
    await page.click('#detailDrawer [data-act="open-editor-single"]');
    assert("Tag Editor opens modal dialog", await page.locator("#tagEditorDialog[open]").count() === 1);
    const hasKindSelector = await page.evaluate(() => /ジャンル|任意/.test(document.querySelector("#tagEditorDialog").textContent));
    assert("Tag Editor has ZERO genre/custom kind selectors", !hasKindSelector);

    // Tab trap check
    const tabStaysInside = await page.evaluate(() => {
      const dlg = document.querySelector("#tagEditorDialog");
      const btns = [...dlg.querySelectorAll("input:enabled, button:enabled, summary")].filter((e) => e.getClientRects().length > 0);
      btns[btns.length - 1].focus();
      return dlg.contains(document.activeElement);
    });
    await page.keyboard.press("Tab");
    const wrappedToFirst = await page.evaluate(() => document.querySelector("#tagEditorDialog").contains(document.activeElement));
    assert("Modal Tab trap stays inside Tag Editor", tabStaysInside && wrappedToFirst);

    // Add tag + remove tag + test dirty Cancel guard
    await page.fill("#editorTagAddInput", "テスト検証タグ");
    await page.press("#editorTagAddInput", "Enter");
    await page.click('.etag[data-val="コール入り"]');
    const diffText = await page.locator("#editorDiffStrip").textContent();
    assert("Proof diff shows pending +1 and -1 before Save", /＋1件追加/.test(diffText) && /−1件除外/.test(diffText));

    // Press Escape -> dirty guard appears; click 編集に戻る -> draft intact; click キャンセル -> 破棄して閉じる
    await page.keyboard.press("Escape");
    assert("Escape with dirty draft shows discard guard", await page.locator(".discard-bar").count() === 1);
    await page.click('[data-act="ed-stay"]');
    assert("Continuing edit preserves pending diff", await page.locator("#editorDiffStrip").count() === 1);
    await page.click('#editorFoot [data-act="ed-close"]');
    await page.click('[data-act="ed-discard"]');
    assert("Discard closes editor and discards draft", await page.locator("#tagEditorDialog[open]").count() === 0);

    // Reopen, verify unchanged, make edit + save
    await page.click('#detailDrawer [data-act="open-editor-single"]');
    // First test no-op save does NOT bump revision
    const revBeforeNoop = await page.evaluate(() => window.FKP.snapshot.revision);
    await page.click("#editorSaveBtn");
    const revAfterNoop = await page.evaluate(() => window.FKP.snapshot.revision);
    assert("No-op save preserves revision without bump", revBeforeNoop === revAfterNoop);

    // Now edit & save for real (also check ASCII-case fold "pop" doesn't duplicate "Pop")
    await page.click('#detailDrawer [data-act="open-editor-single"]');
    await page.fill("#editorTagAddInput", "pop");
    await page.press("#editorTagAddInput", "Enter");
    const duplicateAdded = await page.evaluate(() => window.FKP.E.add.length);
    assert("Typing 'pop' folds onto existing 'Pop' without duplicating", duplicateAdded === 0, `addLen=${duplicateAdded}`);

    await page.fill("#editorTagAddInput", "本番前確認");
    await page.press("#editorTagAddInput", "Enter");
    await page.click('.etag[data-val="コール入り"]');
    await page.click("#editorSaveBtn");
    const afterSave = await page.evaluate(() => ({
      rev: window.FKP.snapshot.revision,
      tags: [...document.querySelectorAll("#detailDrawer .detail-tags .chip")].map((c) => c.textContent.trim()),
      untouched: window.FKP.tagService.verifyAudioFilesUntouched(),
    }));
    assert("Save bumps revision and updates Detail tags", afterSave.rev === "track-tags-v2:2" && afterSave.tags.includes("本番前確認") && !afterSave.tags.includes("コール入り"));
    assert("Audio files untouched after save", afterSave.untouched.ok === true, `tracks=${afterSave.untouched.totalTracks}`);

    // Close detail with Escape -> focus returns to row, 3-condition search preserved
    await page.keyboard.press("Escape");
    const afterEsc = await page.evaluate(() => ({
      drawerHidden: document.querySelector("#detailDrawer").hidden,
      activeRowId: document.activeElement?.closest(".row")?.dataset.id,
      clausesLen: window.FKP.S.clauses.length,
    }));
    assert("Escape closes Detail, restores focus to row, preserves search", afterEsc.drawerHidden && afterEsc.activeRowId === "24830" && afterEsc.clausesLen === 3);

    // =========================================================================
    // 2. Advanced Search: 9 conditions, Pause, OR, yearUnset, 0-match recovery
    // =========================================================================
    await page.goto(`${baseUrl}?capture=1`, { waitUntil: "domcontentloaded" });
    await page.evaluate(() => window.FKP.scenario("search-9cond"));
    const nineInfo = await page.evaluate(() => {
      const body = document.querySelector("#lensBody");
      return {
        rows: document.querySelectorAll(".ledger-row").length,
        scrollable: body.scrollHeight > body.clientHeight + 2,
        firstRowTop: document.querySelector(".row")?.getBoundingClientRect().top ?? null,
      };
    });
    assert("9-condition Organizer shows all 9 rows without scroll on 1280x900", nineInfo.rows === 9 && !nineInfo.scrollable && nineInfo.firstRowTop === 218, JSON.stringify(nineInfo));

    // Toggle pause on restrictive condition ('コール入り') -> unpause restores -> resume-all clears all pauses
    const countBeforePause = await page.evaluate(() => window.FKP.result.length);
    const callSwitch = page.locator('.ledger-row', { hasText: 'コール入り' }).locator('[data-act="toggle-clause"]');
    await callSwitch.click();
    const countAfterPause = await page.evaluate(() => window.FKP.result.length);
    await callSwitch.click();
    const countAfterUnpause = await page.evaluate(() => window.FKP.result.length);
    await page.click('[data-act="resume-all"]');
    const pausedAfterResumeAll = await page.evaluate(() => window.FKP.S.clauses.filter((c) => !c.on).length);
    assert("Pause widens, unpause restores, and resume-all clears pauses", countAfterPause > countBeforePause && countAfterUnpause === countBeforePause && pausedAfterResumeAll === 0, `${countBeforePause} -> ${countAfterPause} -> ${countAfterUnpause}, paused=${pausedAfterResumeAll}`);

    // yearUnset semantics (excludes pending auto, includes pending manual unset, always AND)
    await page.evaluate(() => window.FKP.scenario("year-unset"));
    const unsetInfo = await page.evaluate(() => {
      const titles = window.FKP.result.map((s) => s.title);
      window.FKP.S.clauses.push({ id: 999, kind: "tag", key: "tag:pop", value: "Pop", on: true });
      window.FKP.S.mode = "any";
      window.FKP.update();
      const orWithUnsetTitles = window.FKP.result.map((s) => s.title);
      return {
        excludesPendingAuto: !titles.includes("スキャン待機中の新着ミックス"),
        includesPendingManualUnset: titles.includes("年未設定固定の新着ミックス"),
        // In OR mode with tag:pop, yearUnset is STILL AND so no track with a year should match!
        orWithUnsetAllYearless: window.FKP.result.every((s) => {
          const st = window.FKP.snapshot.tracks[s.path];
          return !st.effective.some((t) => t.kind === "year");
        }),
        orCount: orWithUnsetTitles.length,
      };
    });
    assert("yearUnset excludes pending-auto & includes manual-unset", unsetInfo.excludesPendingAuto && unsetInfo.includesPendingManualUnset);
    assert("yearUnset stays AND even in OR mode", unsetInfo.orWithUnsetAllYearless && unsetInfo.orCount > 0, `orCount=${unsetInfo.orCount}`);

    // 0-match contradiction recovery
    await page.evaluate(() => window.FKP.scenario("search-zero"));
    assert("2-year AND renders contradiction recovery", /制作年の条件が重なっている/.test(await page.locator("#rowsEmpty").textContent()));
    await page.click('#rowsEmpty [data-act="set-mode"]');
    assert("1-click OR switch recovers tracks from 0-match", (await page.evaluate(() => window.FKP.result.length)) > 1000);

    // =========================================================================
    // 3. Tag Editor Contracts: 114 tags, >128 limit, Year conflict/future/invalid,
    //    Embedded suppress+restore, Bulk lock & hash collapse, Failures
    // =========================================================================
    // 3a. 114 tags + 128 tag limit + 128 char limit
    await page.evaluate(() => window.FKP.scenario("edit-many"));
    const manyInfo = await page.evaluate(() => ({
      renderedButtons: document.querySelectorAll("#editorTagListWrap .etag").length,
      hasFilterInput: !!document.querySelector("#editorTagFilterInput"),
    }));
    assert("114-tag track collapses to 12 initial chips + inline filter", manyInfo.renderedButtons === 12 && manyInfo.hasFilterInput, JSON.stringify(manyInfo));
    await page.fill("#editorTagFilterInput", "原曲");
    const filteredMany = await page.locator("#editorTagListWrap .etag").count();
    assert("114-tag inline filter narrows list live", filteredMany >= 30, `filtered=${filteredMany}`);

    // Try >128 char tag validation
    await page.fill("#editorTagAddInput", "あ".repeat(129));
    await page.click("#editorTagAddBtn");
    assert(">128 scalar tag blocked cleanly", /128文字/.test(await page.locator("#editorFoot").textContent()));

    // 3b. Year conflict (月面行進曲) + future/invalid candidates (未来電波プロトコル)
    await page.evaluate(() => window.FKP.scenario("edit-year-conflict"));
    const conflictCands = await page.locator(".cand-box [data-act='ed-adopt-year']").count();
    assert("Year conflict offers 2015, 2014, and 2012 adopt buttons", conflictCands === 3);
    await page.click('.cand-box [data-act="ed-adopt-year"][data-val="2015"]');
    await page.click("#editorSaveBtn");
    assert("Adopting candidate year 2015 saves cleanly", await page.evaluate(() => {
      const s = window.FK.songs.find((x) => x.title.includes("月面行進曲"));
      return window.FKP.snapshot.tracks[s.path].effective.find((t) => t.kind === "year")?.value === "2015";
    }));

    // Future / invalid track
    await page.evaluate(() => {
      const s = window.FK.songs.find((x) => x.title.includes("未来電波プロトコル"));
      window.FKP.openEditor([s]);
    });
    const futureText = await page.locator(".cand-box").textContent();
    assert("Future (2099) and invalid (abcd) diagnostics shown clearly", /2099.*未来/.test(futureText) && /abcd.*解釈不可/.test(futureText));
    await page.click('#editorHead [data-act="ed-close"], [data-act="ed-close"]');

    // 3c. Embedded tag suppression & restore
    await page.evaluate(() => {
      window.FKP.scenario("detail");
      window.FKP.openEditor([window.FK.songs[0]], { detailsOpen: true });
    });
    await page.click('[data-act="ed-restore-tag"][data-val="Electronic"]');
    await page.click("#editorSaveBtn");
    assert("Restoring suppressed auto tag Electronic restores it in effective tags", await page.evaluate(() =>
      window.FKP.snapshot.tracks[window.FK.songs[0].path].effective.some((t) => t.value === "Electronic")
    ));

    // 3d. Bulk edit: locked targets, shared-hash collapse, mixed-state explicit buttons, hidden track untouched
    await page.evaluate(() => window.FKP.scenario("edit-bulk"));
    const bulkInfo = await page.evaluate(() => {
      const scope = document.querySelector(".editor-scope")?.textContent || "";
      const defaultYearMode = window.FKP.E.yearMode;
      const mixedRow = [...document.querySelectorAll(".bulk-row")].find((r) => r.textContent.includes("2/3曲（混在）"));
      const hasBothMixedBtns = mixedRow && mixedRow.querySelector('[data-act="ed-bulk-add"]') && mixedRow.querySelector('[data-act="ed-toggle-rm"]');
      return { scope, defaultYearMode, hasBothMixedBtns: !!hasBothMixedBtns };
    });
    assert("Bulk edit shows shared hash & hidden exclusion, defaults year to unchanged", /3曲/.test(bulkInfo.scope) && /2件/.test(bulkInfo.scope) && /対象外/.test(bulkInfo.scope) && bulkInfo.defaultYearMode === "unchanged");
    assert("Bulk mixed tag offers explicit '全曲に追加' and '全曲から外す'", bulkInfo.hasBothMixedBtns);
    await page.fill("#editorTagAddInput", "一括共通タグ");
    await page.press("#editorTagAddInput", "Enter");
    await page.click("#editorSaveBtn");
    const afterBulk = await page.evaluate(() => ({
      flac: window.FKP.snapshot.tracks[window.FK.songs[0].path].effective.some((t) => t.value === "一括共通タグ"),
      mp3: window.FKP.snapshot.tracks[window.FK.songs[2].path].effective.some((t) => t.value === "一括共通タグ"),
      hiddenTrackUntouched: !window.FKP.snapshot.tracks[window.FK.songs[8].path].effective.some((t) => t.value === "一括共通タグ"),
    }));
    assert("Bulk save applies to visible targets only and skips hidden selection", afterBulk.flac && afterBulk.mp3 && afterBulk.hiddenTrackUntouched);

    // 3e. Non-Funkot editable while queue-gated; unresolved hash blocks editing
    await page.evaluate(() => {
      window.FKP.scenario("base");
      const nonFunkot = window.FK.songs.find((s) => s.title.includes("夕暮れアコースティック"));
      window.FKP.S.open = nonFunkot.id;
      window.FKP.render();
    });
    const nonFunkotBtns = await page.evaluate(() => ({
      addDisabled: document.querySelector('#detailDrawer [data-act="add"]')?.disabled,
      editDisabled: document.querySelector('#detailDrawer [data-act="open-editor-single"]')?.disabled,
    }));
    assert("Non-Funkot track is queue-disabled but tag-editable", nonFunkotBtns.addDisabled === true && nonFunkotBtns.editDisabled === false);

    await page.evaluate(() => {
      const unresolved = window.FK.songs.find((s) => s.content_hash === null);
      window.FKP.S.open = unresolved.id;
      window.FKP.render();
    });
    assert("Unresolved identity track disables tag editing", (await page.locator('#detailDrawer [data-act="open-editor-single"]').isDisabled()) === true);

    // 3f. Failure & Conflict safety: stale_revision keeps draft across reload, identity_changed blocks Save, persist_failed keeps draft
    await page.evaluate(() => window.FKP.scenario("edit-conflict"));
    await page.click('#editorFoot [data-act="ed-reload"]');
    assert("Reload after stale_revision preserves draft & allows save", await page.evaluate(() => window.FKP.E.add.includes("再読込待ちタグ") && window.FKP.E.reloaded === true));
    await page.click("#editorSaveBtn");
    assert("Save succeeds cleanly after reload", await page.evaluate(() =>
      window.FKP.snapshot.tracks[window.FK.songs[0].path].effective.some((t) => t.value === "再読込待ちタグ")
    ));

    await page.evaluate(() => window.FKP.scenario("edit-identity"));
    assert("identity_changed disables Save & does not show Reload", (await page.locator("#editorSaveBtn").isDisabled()) && (await page.locator('[data-act="ed-reload"]').count()) === 0);

    await page.evaluate(() => window.FKP.scenario("edit-fail"));
    assert("persist_failed keeps draft intact", await page.evaluate(() => window.FKP.E.add.includes("保存失敗下書きタグ")));

    await page.evaluate(() => window.FKP.scenario("edit-readonly"));
    assert("store_read_only disables Save and tag input", (await page.locator("#editorSaveBtn").isDisabled()) && (await page.locator("#editorTagAddInput").isDisabled()));

    // Check Desktop A11y & Overflow across key states
    for (const scn of ["search-basic", "search-9cond", "detail", "edit-single", "edit-bulk", "edit-conflict"]) {
      await page.evaluate((s) => window.FKP.scenario(s), scn);
      await checkA11yAndOverflow(page, `desktop/${scn}`);
    }

    // 200% Text Enlargement on 1280x900
    await page.evaluate(() => {
      window.FKP.scenario("search-3and");
      document.documentElement.style.fontSize = "200%";
    });
    await checkA11yAndOverflow(page, "text200/search-3and");
    await page.evaluate(() => {
      window.FKP.scenario("detail");
    });
    await checkA11yAndOverflow(page, "text200/detail");
    await page.evaluate(() => {
      document.documentElement.style.fontSize = "";
    });

    // Final audio file immutability check
    const finalUntouched = await page.evaluate(() => window.FKP.tagService.verifyAudioFilesUntouched());
    assert("Final audio-file immutability proof across all 24,831 tracks", finalUntouched.ok === true);
    await ctx.close();

    // =========================================================================
    // 4. Touch / Narrow (412x915), Keyboard (412x510), & 200% Zoom (640x450)
    // =========================================================================
    const { ctx: tCtx, page: tPage } = await openContext(browser, { viewport: { width: 412, height: 915 }, hasTouch: true, isMobile: true });
    await tPage.goto(`${baseUrl}?capture=1&input=touch`, { waitUntil: "domcontentloaded" });

    // End-to-end touch flow
    await tPage.tap("#finderInput");
    await tPage.fill("#lensInput", "2015");
    await tPage.tap('#suggList .sugg[data-kind="year"][data-val="2015"]');
    await tPage.fill("#lensInput", "日本人");
    await tPage.tap('#suggList .sugg[data-key="tag:日本人トラックメーカー"]');
    await tPage.fill("#lensInput", "anison");
    await tPage.tap('#suggList .sugg[data-key="tag:アニソンremix"]');
    await tPage.tap('#lensFoot [data-act="close-lens"]');
    assert("Narrow touch 3-condition AND yields 45 tracks", (await tPage.evaluate(() => window.FKP.result.length)) === 45);

    await tPage.tap(".row[data-id='24830'] .row-main");
    assert("Narrow Detail opens full-screen above bottom bar", await tPage.evaluate(() => {
      const r = document.querySelector("#detailDrawer").getBoundingClientRect();
      return r.width === 412 && r.height === 915;
    }));
    await tPage.tap('#detailDrawer [data-act="open-editor-single"]');
    assert("Narrow Tag Editor opens cleanly", (await tPage.locator("#tagEditorDialog[open]").count()) === 1);
    await tPage.tap('#editorFoot [data-act="ed-close"]');

    // Check touch targets >= 44px and zero overflow across states
    for (const scn of ["search-basic", "search-9cond", "detail", "edit-single", "edit-bulk", "edit-conflict"]) {
      await tPage.evaluate((s) => window.FKP.scenario(s), scn);
      await checkA11yAndOverflow(tPage, `narrow/${scn}`, { minTouch: 44 });
    }

    // Keyboard open simulation (412x510)
    await tPage.setViewportSize({ width: 412, height: 510 });
    await tPage.evaluate(() => window.FKP.scenario("edit-single"));
    const kbEditorOk = await tPage.evaluate(() => {
      const save = document.querySelector("#editorSaveBtn").getBoundingClientRect();
      return save.bottom <= 510 && save.height >= 44 && document.documentElement.scrollWidth <= 413;
    });
    assert("Keyboard-open viewport (412x510) keeps editor Save button visible", kbEditorOk);

    // 200% Page Zoom simulation (640x450)
    await tPage.setViewportSize({ width: 640, height: 450 });
    await tPage.evaluate(() => window.FKP.scenario("edit-conflict"));
    const zoom200Ok = await tPage.evaluate(() => {
      const save = document.querySelector("#editorSaveBtn").getBoundingClientRect();
      return save.bottom <= 450 && document.documentElement.scrollWidth <= 641;
    });
    assert("200% zoom viewport (640x450) keeps editor Save reachable without overflow", zoom200Ok);

    await tCtx.close();
  } finally {
    await browser.close();
  }

  const passed = results.filter((r) => r.ok).length;
  const failed = results.filter((r) => !r.ok).length;
  const summary = { passed, failed, total: results.length, checks: results };
  fs.writeFileSync(path.join(dir, "verify-result.json"), JSON.stringify(summary, null, 2));
  console.log(`\nSUMMARY: ${passed}/${results.length} passed (${failed} failed)`);
  if (failed > 0) process.exit(1);
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});

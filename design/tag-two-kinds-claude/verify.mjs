// Drives the prototype with real mouse, keyboard and touch input and checks the
// two-kind contract, the save/conflict semantics and the accessibility basics.
//   node verify.mjs <path-to-node_modules/playwright>
// Expected values are computed from the synthetic data with an independent matcher,
// not with the page's own filter code.
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
import { writeFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2] || "playwright");
const url = (s = "base", extra = "") => `${pathToFileURL(resolve("index.html")).href}?s=${s}${extra}`;
const results = [];
const check = (name, ok, detail) => { results.push({ name, ok: !!ok, ...(detail !== undefined ? { detail } : {}) }); if (!ok) console.log("FAIL", name, detail ?? ""); };

const browser = await chromium.launch();
const errors = [];
async function open(vp, opts = {}) {
  const ctx = await browser.newContext({ viewport: vp, hasTouch: !!opts.touch, isMobile: !!opts.touch, reducedMotion: "reduce" });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  return { ctx, page };
}
// independent expected counts: walk the data through the service's per-track state
const expect = (page, fn) => page.evaluate(`(() => { const D = FKP.D, S = FKP.S; let n = 0; for (const r of D.tracks) { const s = r.content_hash ? S.stateOf(r.content_hash) : null; const keys = new Set(s ? s.effective.map(t => t.key) : []); if ((${fn})(r, s, keys)) n++; } return n; })()`);
const shown = (page) => page.evaluate(() => FKP.results().length);
const opts = (page) => page.$$eval("#suggest [role=option]", (os) => os.map((o) => o.getAttribute("aria-label") || o.textContent.trim()));
const snapMedia = (page) => page.evaluate(() => JSON.stringify([FKP.D.media, FKP.D.tracks.map((t) => t.path)]));

// ================= A. search on desktop =================
{
  const { ctx, page } = await open({ width: 1280, height: 900 });
  await page.goto(url());
  await page.evaluate(() => document.fonts.ready);
  const media0 = await snapMedia(page);
  await page.keyboard.press("/");
  check("A0 slash focuses the search field", await page.evaluate(() => document.activeElement.id === "q"));
  await page.keyboard.type("2015");
  const o2015 = await opts(page);
  check("A1 '2015' offers the year and the tag as separate rows", o2015.some((o) => o.startsWith("制作年 2015")) && o2015.some((o) => o.startsWith("タグ 2015")), o2015);
  check("A1 the ambiguity is stated in words", await page.isVisible("#sgHint"));
  const yearCount = await expect(page, "(r,s,k)=>k.has('year:2015')"), tagCount = await expect(page, "(r,s,k)=>k.has('tag:2015')");
  check("A1 year and tag counts differ and match the data", yearCount !== tagCount && o2015.some((o) => o.includes(`加えると${yearCount}曲`)) && o2015.some((o) => o.includes(`加えると${tagCount}曲`)), { yearCount, tagCount });
  await page.keyboard.press("Enter");
  check("A2 Enter adds 制作年 2015 (first row) and clears the field", await page.evaluate(() => JSON.stringify(FKP.st.keys) === '["year:2015"]' && document.getElementById("q").value === ""));
  await page.keyboard.type("日本人");
  const ojp = await opts(page);
  check("A3 similar names stay separate and are marked", ojp.some((o) => o.startsWith("タグ 日本人トラックメーカー")) && ojp.some((o) => o.startsWith("タグ 日本人トラックメイカー")) && (await page.locator("#suggest .sg-sub", { hasText: "似た名前" }).count()) >= 2);
  await page.click('#suggest [role=option][aria-label^="タグ 日本人トラックメーカー"]');
  await page.keyboard.type("アニソン");
  await page.click('#suggest [role=option][aria-label^="タグ アニソンremix"]');
  const want3 = await expect(page, "(r,s,k)=>k.has('year:2015')&&k.has('tag:日本人トラックメーカー')&&k.has('tag:アニソンremix')");
  check("A4 2015年 AND 日本人トラックメーカー AND アニソンremix matches the data", (await shown(page)) === want3 && want3 > 0, { want3 });
  check("A4 the sentence reads year then tags with words, no kind badges", (await page.textContent("#terms")).replace(/\s/g, "").startsWith("2015年かつ「日本人トラックメーカー」かつ「アニソンremix」"));
  const top3 = await page.evaluate(() => document.querySelector("#rows li").getBoundingClientRect().top);
  // Pop from the file and Pop typed by the user are one condition
  await page.keyboard.type("pop");
  const opop = await opts(page);
  const popRows = opop.filter((o) => /^タグ Pop、/.test(o));
  check("A5 embedded and manual Pop appear as one candidate", popRows.length === 1, opop);
  const popAll = await expect(page, "(r,s,k)=>k.has('tag:Pop')");
  const popOrigins = await page.evaluate(() => { const o = new Set(); for (const r of FKP.D.tracks) { const s = r.content_hash && FKP.S.stateOf(r.content_hash); const t = s && s.effective.find((x) => x.key === "tag:Pop"); if (t) o.add(t.origin); } return [...o].sort(); });
  check("A5 the Pop candidate counts every origin", opop.some((o) => o.startsWith("タグ Pop、") ) && (await page.textContent("#suggest")).includes(`${popAll.toLocaleString("ja-JP")}曲中`) && popOrigins.join() === "both,embedded,manual", { popAll, popOrigins });
  await page.keyboard.press("Escape"); await page.keyboard.press("Escape");
  // 9 conditions stay on one line
  await page.evaluate(() => { FKP.st.keys.push("tag:Funkot", "tag:Pop", "tag:ピークタイム", "tag:コール", "tag:女性ボーカル", "tag:真夜中のテレビ放送が終わったあとにだけ流れる幻のファンコット特集"); FKP.st.mode = "any"; FKP.render(); });
  const h9 = await page.evaluate(() => document.getElementById("sentence").getBoundingClientRect().height);
  const top9 = await page.evaluate(() => document.querySelector("#rows li").getBoundingClientRect().top);
  check("A6 nine conditions keep one line and the list does not move", h9 <= 48 && Math.abs(top9 - top3) < 1, { h9, top3, top9 });
  check("A6 folded conditions are counted", /ほか \d+件/.test(await page.textContent("#tMore")));
  const wantAny = await expect(page, "(r,s,k)=>['year:2015','tag:日本人トラックメーカー','tag:アニソンremix','tag:Funkot','tag:Pop','tag:ピークタイム','tag:コール','tag:女性ボーカル','tag:真夜中のテレビ放送が終わったあとにだけ流れる幻のファンコット特集'].some(x=>k.has(x))");
  check("A6 'どれか1つ' is the current global any mode", (await shown(page)) === wantAny, { wantAny });
  await page.click("#tMore");
  check("A7 the sheet lists all nine with a removal count each", (await page.locator("#sheet .c-row").count()) === 9 && (await page.locator("#sheet .c-n").first().textContent()).startsWith("外すと"));
  await page.click('#sheet input[value=all]');
  check("A7 switching to すべて満たす applies to all conditions", await page.evaluate(() => FKP.st.mode === "all"));
  await page.keyboard.press("Escape");
  check("A7 Escape closes the sheet and returns focus to its opener", await page.evaluate(() => document.getElementById("sheet").hidden && ["tMore", "tLogic", "q"].includes(document.activeElement.id)));
  // zero results and relaxing
  check("A8 zero results show ways to relax with counts", (await shown(page)) === 0 && (await page.locator("#empty .relax button").count()) > 0);
  const relaxText = await page.locator("#empty .relax button").first().textContent();
  await page.locator("#empty .relax button").first().click();
  check("A8 a relax action gives the promised count", (await shown(page)) === Number(relaxText.match(/([\d,]+)曲/)[1].replace(/,/g, "")), relaxText);
  // remove one condition with one click on desktop
  await page.evaluate(() => { FKP.st.keys = ["year:2015", "tag:日本人トラックメーカー", "tag:アニソンremix"]; FKP.st.mode = "all"; FKP.render(); });
  await page.hover('.term[data-k="tag:アニソンremix"]');
  await page.click('.term[data-k="tag:アニソンremix"] .t-x');
  check("A9 one click removes one condition", await page.evaluate(() => FKP.st.keys.length === 2));
  // two years in AND are explained
  await page.evaluate(() => { FKP.st.keys = ["year:2014", "year:2015", "tag:日本人トラックメーカー"]; FKP.render(); });
  check("A10 two years in すべて満たす are explained as impossible", (await page.textContent("#note")).includes("制作年は1曲に1つだけです") && (await shown(page)) === 0);
  await page.click('#note [data-fix="last"]');
  check("A10 the fix keeps the last year", await page.evaluate(() => JSON.stringify(FKP.st.keys) === '["year:2015","tag:日本人トラックメーカー"]'));
  // year unset excludes pending metadata
  await page.evaluate(() => { FKP.st.keys = []; FKP.render(); });
  await page.fill("#q", "年な");
  await page.click('#suggest [role=option][aria-label^="制作年なし"]');
  const wantUnset = await expect(page, "(r,s,k)=>!!s && !s.effective.some(t=>t.kind==='year') && (s.manual.year.mode==='unset' || s.metadata_status!=='pending')");
  check("A11 制作年なし excludes pending metadata", (await shown(page)) === wantUnset && (await page.textContent("#note")).includes("含めていません"), { wantUnset });
  // proposal toggle is labelled as a proposal
  await page.evaluate(() => { FKP.st.yearUnset = false; FKP.st.keys = ["year:2014", "year:2015"]; FKP.render(); });
  await page.check("#demoProposal");
  check("A12 the per-year OR proposal is labelled as a new spec", (await page.textContent("#note")).includes("提案中の仕様") && (await shown(page)) === (await expect(page, "(r,s,k)=>k.has('year:2014')||k.has('year:2015')")));
  await page.uncheck("#demoProposal");
  check("A* audio data unchanged by searching", (await snapMedia(page)) === media0);
  await ctx.close();
}

// ================= B + C on desktop =================
{
  const { ctx, page } = await open({ width: 1280, height: 900 });
  await page.goto(url("three"));
  await page.evaluate(() => document.fonts.ready);
  const media0 = await snapMedia(page);
  const F = await page.evaluate(() => Object.fromEntries(Object.entries(FKP.D.featured).map(([k, r]) => [k, { id: r.id, path: r.path, hash: r.content_hash }])));
  const listTop0 = await page.evaluate(() => document.querySelector("#rows li").getBoundingClientRect());
  await page.click(`.row-main[data-id="${F.signalMp3.id}"]`);
  check("B1 opening a track focuses its title in the side sheet", await page.evaluate(() => document.activeElement.id === "dTitle"));
  const listTop1 = await page.evaluate(() => document.querySelector("#rows li").getBoundingClientRect());
  check("B1 the sheet replaces the dock, it is not a third column", await page.evaluate(() => !document.querySelector(".dock")) && listTop1.top === listTop0.top, { w0: listTop0.width, w1: listTop1.width });
  const primary = await page.evaluate(() => { const d = document.querySelector(".detail").cloneNode(true); d.querySelector(".tech")?.remove(); return d.textContent; });
  check("B2 the first layer shows no origin or kind labels", !/手動|ファイルから|埋め込み|ジャンル|任意/.test(primary), primary.slice(0, 200));
  check("B2 the first layer shows length, format, year and tags", /4:58/.test(primary) && primary.includes("MP3") && primary.includes("2015年") && primary.includes("アニソンremix"));
  check("B3 the same-name FLAC is identified", primary.includes("同じ名前の別のファイル") && primary.includes("FLAC"));
  await page.click("#dTech summary");
  const tech = await page.textContent("#dTech");
  check("B4 the second layer explains origins (file / manual / both)", tech.includes("ファイルと手動の両方") && tech.includes("Pop") && tech.includes("ファイルから") && tech.includes("録音日"));
  await page.keyboard.press("Escape");
  check("B5 Escape returns to the same row with conditions kept", await page.evaluate((id) => document.activeElement.dataset.id == id && FKP.st.keys.length === 3, F.signalMp3.id));
  // conflict year from detail to editor
  await page.evaluate((id) => FKP.openDetail(id), F.conflict.id);
  check("B6 conflicting years are explained in the first layer", (await page.textContent(".detail")).includes("年が食い違っています"));
  await page.click('[data-act="edit-year"]');
  check("B6 '年を選ぶ' opens the editor with the year open", await page.evaluate(() => document.getElementById("eYearBox").open));
  await page.click('[data-cand="2015"]');
  check("C1 choosing a candidate makes a manual set", await page.evaluate(() => FKP.st.edit.year.mode === "set" && FKP.st.edit.year.value === "2015") && (await page.textContent(".diff")).includes("制作年"));
  await page.keyboard.press("Escape");
  check("C2 Escape discards the draft and offers undo", (await page.textContent("#toast")).includes("下書きを破棄しました"));
  await page.click("#toastAct");
  check("C2 undo restores the draft", await page.evaluate(() => FKP.st.edit && FKP.st.edit.year?.value === "2015"));
  await page.click('[data-act="cancel"]');
  // single-track daily edit: +1 −1, explicit save
  await page.evaluate((id) => FKP.openDetail(id), F.signalMp3.id);
  await page.click('[data-act="edit"]');
  check("C3 the editor opens focused on the tag field", await page.evaluate(() => document.activeElement.id === "eAdd"));
  await page.keyboard.type("コール");
  await page.keyboard.press("Enter");
  await page.click('[data-rem="Pop"]');
  const diff = await page.textContent(".diff");
  check("C3 the pending diff lists ＋コール and −Pop before saving", diff.includes("＋コール") && diff.includes("−Pop") && diff.includes("2件"));
  check("C3 removing a file value says the file is not rewritten", (await page.textContent(".df-note")).includes("ファイルは変えず"));
  await page.keyboard.press("Control+Enter");
  await page.waitForTimeout(250);
  const req = await page.evaluate(() => FKP.lastRequest);
  check("C4 the request is the update_track_tags patch shape", JSON.stringify(req) === JSON.stringify({ targets: [{ path: F.signalMp3.path, expected_hash: F.signalMp3.hash }], expected_revision: req.expected_revision, patch: { add: ["コール"], remove: ["Pop"] } }) && /^r\d+$/.test(req.expected_revision), req);
  const after = await page.evaluate((h) => FKP.S.stateOf(h), F.signalMp3.hash);
  check("C4 saved: コール added, Pop suppressed (it was in the file and manual)", after.effective.some((t) => t.key === "tag:コール" && t.origin === "manual") && !after.effective.some((t) => t.key === "tag:Pop") && after.manual.suppressed_auto_tags.includes("Pop") && !after.manual.manual_additions.includes("Pop"));
  check("C4 saving returns to the details with focus on the title", await page.evaluate(() => !FKP.st.edit && document.activeElement.id === "dTitle") && (await page.textContent("#toast")).includes("保存しました"));
  // restore a suppressed tag
  await page.click('[data-act="edit"]');
  await page.click(".supp summary");
  await page.click('.supp [data-add="Pop"]');
  await page.click('[data-act="save"]'); await page.waitForTimeout(250);
  check("C5 a suppressed file tag is restored by an explicit add", (await page.evaluate((h) => FKP.S.stateOf(h), F.signalMp3.hash)).effective.some((t) => t.key === "tag:Pop") && JSON.stringify((await page.evaluate(() => FKP.lastRequest)).patch) === '{"add":["Pop"]}');
  // no-op
  await page.click('[data-act="edit"]');
  await page.click("#eYearBox summary");
  await page.click('input[name=year][value=set]');
  await page.fill("#eYear", "2015");
  await page.click('input[name=year][value=auto]');
  await page.click('[data-act="save"]'); await page.waitForTimeout(250);
  check("C6 a no-op save is reported differently from a change", (await page.textContent("#toast")).includes("変更はありませんでした"));
  // persist_failed keeps the draft and changes nothing
  const man0 = await page.evaluate((h) => JSON.stringify(FKP.D.manual[h]), F.signalMp3.hash);
  await page.click('[data-act="edit"]');
  await page.fill("#eAdd", "夜"); await page.keyboard.press("Enter");
  await page.selectOption("#demoNext", "persist_failed");
  await page.click('[data-act="save"]'); await page.waitForTimeout(250);
  check("C7 a write failure keeps the draft open and the record unchanged", (await page.textContent(".banner")).includes("保存できませんでした") && (await page.textContent(".diff")).includes("＋夜") && (await page.evaluate((h) => JSON.stringify(FKP.D.manual[h]), F.signalMp3.hash)) === man0);
  // stale revision: reload keeps the draft, then saves against the new revision
  await page.selectOption("#demoNext", "stale_revision");
  await page.click('.banner [data-act="save"]'); await page.waitForTimeout(250);
  check("C8 stale_revision keeps the draft and disables save until reload", (await page.textContent(".banner")).includes("ほかの操作で") && await page.isDisabled('.e-btns [data-act="save"]') && (await page.textContent(".diff")).includes("＋夜"));
  await page.click('[data-act="reload"]');
  check("C8 reload shows what the other edit changed and keeps the draft", (await page.textContent(".banner.is-info")).includes("要確認") && (await page.textContent(".diff")).includes("＋夜") && !(await page.isDisabled('.e-btns [data-act="save"]')));
  const revReloaded = await page.evaluate(() => FKP.S.revision());
  await page.click('.e-btns [data-act="save"]'); await page.waitForTimeout(250);
  check("C8 after reload the save uses the new revision", (await page.evaluate((h) => FKP.S.stateOf(h), F.signalMp3.hash)).effective.some((t) => t.key === "tag:夜") && (await page.evaluate(() => FKP.lastRequest.expected_revision)) === revReloaded);
  // identity_changed: never applied to the replaced file
  await page.evaluate((id) => FKP.openDetail(id), F.longTitle.id);
  const longHash = F.longTitle.hash;
  const manLong0 = await page.evaluate((h) => JSON.stringify(FKP.D.manual[h]), longHash);
  await page.click('[data-act="edit"]');
  await page.fill("#eAdd", "夏"); await page.keyboard.press("Enter");
  await page.selectOption("#demoNext", "identity_changed");
  await page.click('[data-act="save"]'); await page.waitForTimeout(250);
  const newHash = await page.evaluate((id) => FKP.D.tracks[id].content_hash, F.longTitle.id);
  check("C9 identity_changed blocks saving and applies nothing to either file", (await page.textContent(".banner")).includes("入れ替わっています") && await page.isDisabled('.e-btns [data-act="save"]') && (await page.evaluate((h) => JSON.stringify(FKP.D.manual[h]), longHash)) === manLong0 && (await page.evaluate((h) => FKP.D.manual[h].manual_additions.length, newHash)) === 0);
  await page.click('[data-act="discard"]');
  // batch: target set fixed at open, data counted per hash, mixed tags explicit
  await page.evaluate(() => { FKP.st.keys = ["year:2015", "tag:日本人トラックメーカー"]; FKP.st.pinned.clear(); FKP.render(); });
  await page.click("#selToggle");
  for (const k of ["signalMp3", "signalFlac", "copyA", "copyB", "conflict"]) await page.check(`[data-sel="${F[k].id}"]`).catch(() => {});
  const selN = await page.evaluate(() => FKP.st.selected.size);
  await page.click("#batchEdit");
  const head = await page.textContent(".is-edit .d-body");
  check("C10 batch names its fixed targets and the per-data count", head.includes("曲のタグと年") && head.includes("保存されるデータ"), { selN });
  const targets0 = await page.evaluate(() => FKP.st.edit.targets.map((t) => t.path));
  await page.evaluate(() => { FKP.st.keys.push("tag:Funkot"); FKP.render(); });
  check("C10 changing the filter does not change batch targets", JSON.stringify(await page.evaluate(() => FKP.st.edit.targets.map((t) => t.path))) === JSON.stringify(targets0));
  const partial = page.locator(".t-item.is-part[data-menu]").first();
  const partName = await partial.getAttribute("data-menu");
  await partial.click();
  check("C11 a mixed tag asks 'all of them' explicitly", (await page.textContent(".t-menu")).includes("すべてに付ける") && (await page.textContent(".t-menu")).includes("すべてから外す"));
  await page.click(`.t-menu [data-add="${partName}"]`);
  check("C11 the diff says the mixed tag is added to all", (await page.textContent(".diff")).includes(`＋${partName}`) && (await page.textContent(".diff")).includes(`${targets0.length}曲`));
  await page.selectOption("#demoNext", "ok");
  await page.click('.e-btns [data-act="save"]'); await page.waitForTimeout(250);
  const breq = await page.evaluate(() => FKP.lastRequest);
  const uniq = new Set(breq.targets.map((t) => t.expected_hash)).size;
  check("C12 batch request lists every displayed path; data counted by hash", breq.targets.length === targets0.length && uniq < breq.targets.length && (await page.textContent("#toast")).includes(`データ`), { paths: breq.targets.length, uniq });
  // hidden selection is excluded with an explanation
  await page.evaluate(() => { FKP.st.keys = ["year:2015"]; FKP.st.pinned.clear(); FKP.render(); });
  await page.check(`[data-sel="${F.signalMp3.id}"]`).catch(() => {});
  await page.evaluate(() => { FKP.st.keys = ["year:2015", "tag:盆踊り"]; FKP.render(); });
  check("C13 selected rows hidden by the filter are excluded with a reason", (await page.textContent("#selbar")).includes("表示中でない"));
  // read only
  await page.evaluate((id) => { FKP.S.setReadOnly(true); FKP.rebuild(); FKP.openDetail(id); }, F.signalMp3.id);
  check("C14 read-only disables editing with a reason", await page.isDisabled('[data-act="edit"]') && (await page.textContent(".detail")).includes("読み取り専用"));
  // audio data
  const media1 = await page.evaluate(() => JSON.stringify([FKP.D.media, FKP.D.tracks.map((t) => t.path)]));
  const strip = (j, h) => { const [m, p] = JSON.parse(j); delete m[h]; return JSON.stringify([m, p]); };
  check("C* embedded metadata and paths unchanged by every save path", strip(media1, `${longHash}-new`) === media0);
  await ctx.close();
}

// ================= narrow touch, keyboard, zoom =================
async function a11y(page, tag) {
  const unnamed = await page.evaluate(() => [...document.querySelectorAll("button, input, select, [role=option]")].filter((e) => e.offsetParent !== null && !e.closest("#demo")).filter((e) => !(e.getAttribute("aria-label") || e.textContent.trim() || e.labels?.[0]?.textContent.trim() || e.placeholder)).map((e) => e.outerHTML.slice(0, 80)));
  check(`X ${tag}: every visible control has a name`, unnamed.length === 0, unnamed);
  const ov = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check(`X ${tag}: no horizontal overflow`, ov <= 0, ov);
}
{
  const { ctx, page } = await open({ width: 412, height: 915 }, { touch: true });
  await page.goto(url("three"));
  await page.evaluate(() => document.fonts.ready);
  for (const s of ["three", "type-2015", "nine-sheet", "detail", "edit", "batch-menu", "stale", "edit-many"]) {
    await page.goto(url(s)); await page.waitForTimeout(350);
    await a11y(page, `narrow ${s}`);
    const small = await page.evaluate(() => [...document.querySelectorAll("button, input[type=checkbox], input[type=radio], input[type=text], input[type=search], [role=option]")].filter((e) => e.offsetParent !== null && !e.closest("#demo") && !e.closest(".r-add")).map((e) => { const r = (e.closest("label") || e).getBoundingClientRect(); return { h: r.height, w: r.width, t: (e.getAttribute("aria-label") || e.textContent).trim().slice(0, 20) }; }).filter((r) => r.h > 0 && (r.h < 44 || r.w < 44)));
    check(`X narrow ${s}: touch targets ≥44px`, small.length === 0, small.slice(0, 5));
  }
  // tap flow: row → full-screen details → edit → save → back to the list at the same place
  await page.goto(url("three")); await page.waitForTimeout(300);
  await page.evaluate(() => document.querySelector(".results").scrollTop = 400);
  const id = await page.evaluate(() => { const b = [...document.querySelectorAll(".row-main")].find((x) => x.getBoundingClientRect().top > 300); return b.dataset.id; });
  await page.tap(`.row-main[data-id="${id}"]`);
  check("N1 details cover the screen on narrow", await page.evaluate(() => { const r = document.getElementById("side").getBoundingClientRect(); return r.width === innerWidth && r.height === innerHeight; }));
  await page.tap('[data-act="edit"]');
  await page.fill("#eAdd", "雨"); await page.keyboard.press("Enter");
  await page.tap('.e-btns [data-act="save"]'); await page.waitForTimeout(250);
  await page.tap('[data-act="close"]');
  check("N1 back returns to the same list position and row", await page.evaluate((id) => document.querySelector(".results").scrollTop === 400 && document.activeElement.dataset.id === id, id));
  await ctx.close();
}
{
  const { ctx, page } = await open({ width: 412, height: 560 }, { touch: true });
  for (const s of ["edit", "edit-many-find", "stale"]) {
    await page.goto(url(s)); await page.waitForTimeout(350);
    const r = await page.evaluate(() => { const b = document.querySelector('.e-btns [data-act="save"]').getBoundingClientRect(); const f = document.getElementById("eAdd").getBoundingClientRect(); return { save: b.bottom, add: f.top, h: innerHeight }; });
    check(`K ${s}: with the keyboard up, Save stays on screen`, r.save <= r.h, r);
  }
  await page.goto(url("type-anison")); await page.waitForTimeout(350);
  const sg = await page.evaluate(() => { const r = document.getElementById("suggest").getBoundingClientRect(); return { bottom: r.bottom, h: innerHeight, n: document.querySelectorAll("#suggest [role=option]").length }; });
  check("K type-anison: suggestions fit above the keyboard", sg.bottom <= sg.h && sg.n > 0, sg);
  await ctx.close();
}
{
  const { ctx, page } = await open({ width: 640, height: 450 });
  for (const s of ["three", "type-2015", "nine-sheet", "detail", "edit", "batch-menu", "stale"]) {
    await page.goto(url(s)); await page.waitForTimeout(350);
    await a11y(page, `200% ${s}`);
  }
  await ctx.close();
}
await browser.close();
check("no page errors", errors.length === 0, errors);
const pass = results.filter((r) => r.ok).length;
writeFileSync("verify-result.json", JSON.stringify({ pass, total: results.length, results }, null, 2));
console.log(`${pass}/${results.length}`);

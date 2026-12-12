// node verify.mjs <path-to-playwright>
// Drives the prototype with real mouse, keyboard and touch input. Expected counts are
// computed in the page straight from FKSERVICE.stateOf (not from the prototype's own index
// or filter), so the check is independent of the code under test. Writes verify-result.json.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { writeFileSync } from "node:fs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2]);
const url = (s = "base", extra = "") => `${pathToFileURL(join(here, "index.html")).href}?s=${s}&fast=1${extra}`;
const results = [];
const check = (area, name, ok, detail) => { results.push({ area, name, ok: !!ok, ...(detail !== undefined ? { detail } : {}) }); if (!ok) console.log("FAIL", area, name, JSON.stringify(detail)); };

// in-page oracle: current contract, from service states only
const ORACLE = () => {
  window.__oracle = (f) => {
    const D = window.FKDATA, S = window.FKSERVICE;
    let n = 0;
    for (const r of D.tracks) {
      if (!r.content_hash) continue;
      const s = S.stateOf(r.content_hash);
      const ks = new Set(s.effective.map((e) => e.key));
      if (f.text && !`${r.title} ${r.version} ${r.artist}`.normalize("NFKC").toLowerCase().includes(f.text.toLowerCase())) continue;
      const keys = f.keys || [];
      if (keys.length && !(f.mode === "any" ? keys.some((k) => ks.has(k)) : keys.every((k) => ks.has(k)))) continue;
      if (f.yearUnset) {
        if (s.effective.some((e) => e.kind === "year")) continue;
        if (!(s.manual.year.mode === "unset" || s.metadata_status !== "pending")) continue;
      }
      n++;
    }
    return n;
  };
  window.__frozen = () => JSON.stringify(Object.entries(window.FKDATA.media).map(([h, m]) => [h, m.genres, m.candidates, m.metadata_status]));
  window.__paths = () => JSON.stringify(window.FKDATA.tracks.map((r) => [r.path, r.content_hash]));
};
const count = (page) => page.evaluate(() => window.__results().length);
const keys = (page) => page.evaluate(() => [...window.__st.keys]);
async function open(page, s = "base", extra = "") {
  await page.goto(url(s, extra));
  await page.evaluate(ORACLE);
  await page.evaluate(() => window.__ready);
}
const TAG = (v) => `tag:${v.replace(/[A-Z]/g, (c) => c.toLowerCase())}`;
const THREE = ["year:2015", TAG("日本人トラックメーカー"), TAG("アニソンremix")];

const browser = await chromium.launch();

// ============================================================ desktop: search
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  const errors = []; page.on("pageerror", (e) => errors.push(String(e)));
  await open(page);
  const frozen0 = await page.evaluate(() => window.__frozen());
  const paths0 = await page.evaluate(() => window.__paths());

  await page.keyboard.press("/");
  check("search", "/ focuses the one entry", await page.evaluate(() => document.activeElement.id === "q"));
  await page.keyboard.type("2015");
  const opts = await page.locator("#suggest [role=option]").evaluateAll((els) => els.map((e) => ({ name: e.getAttribute("aria-label"), kind: e.dataset.kind })));
  const yearOpt = opts.find((o) => o.kind === "year"), tagOpt = opts.find((o) => o.kind === "tag" && /^タグ 2015、/.test(o.name));
  const nYear = await page.evaluate(() => window.__oracle({ keys: ["year:2015"] })), nTag = await page.evaluate(() => window.__oracle({ keys: ["tag:2015"] }));
  check("search", "2015 offers a year and a same-named tag as separate options", yearOpt && tagOpt, opts.map((o) => o.name));
  check("search", "option counts match the library (year / tag)", yearOpt?.name.includes(`${nYear.toLocaleString("ja-JP")}曲`) && tagOpt?.name.includes(`${nTag.toLocaleString("ja-JP")}曲`), { nYear, nTag });
  check("search", "same-name note says they are different conditions", /別の条件です/.test(await page.locator(".sg-hint").innerText()));
  check("search", "no AND/OR, pause or NOT control by default", (await page.getByRole("radio").count()) === 0 && (await page.getByText(/一時停止|これ以外|休止/).count()) === 0);
  await page.keyboard.press("Enter");
  check("search", "Enter takes the year (the first option)", JSON.stringify(await keys(page)) === JSON.stringify(["year:2015"]));
  await page.keyboard.type("日本人");
  const after = await page.locator(".sg.is-active").getAttribute("aria-label");
  const nAfter = await page.evaluate((k) => window.__oracle({ keys: ["year:2015", k] }), TAG("日本人トラックメーカー"));
  check("search", "with a condition set, an option shows library total and 'adds to' count separately", after.includes("ライブラリ全体で") && after.includes(`足すと${nAfter.toLocaleString("ja-JP")}曲`), after);
  await page.keyboard.press("Enter");
  await page.keyboard.type("アニソン");
  await page.keyboard.press("Enter");
  const k3 = await keys(page);
  const n3 = await page.evaluate((k) => window.__oracle({ keys: k }), THREE);
  check("search", "3-condition AND by typing and Enter x3 (6 actions)", JSON.stringify(k3) === JSON.stringify(THREE), k3);
  check("search", "3-condition AND count matches the contract", (await count(page)) === n3, { got: await count(page), n3 });
  const top3 = await page.locator("#rows .row").first().boundingBox();
  const lineH3 = (await page.locator("#line").boundingBox()).height;

  // similar names stay separate tags; ASCII-case variants are one tag
  await page.keyboard.type("日本人トラックメ");
  const sim = await page.locator("#suggest [role=option]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label")));
  check("search", "a near-spelling is offered as a different tag, labelled 似た名前", sim.some((n) => n.includes("日本人トラックメイカー") && n.includes("似た名前")), sim);
  await page.keyboard.press("Escape"); await page.fill("#q", "");
  await page.keyboard.type("pop");
  const pops = await page.locator("#suggest [role=option]").evaluateAll((els) => els.filter((e) => e.dataset.kind === "tag").map((e) => e.getAttribute("aria-label")).filter((n) => /^タグ pop、/i.test(n)));
  check("search", "Pop / POP are one tag (ASCII fold, Tag::key) with one option", pops.length === 1, pops);
  await page.fill("#q", ""); await page.keyboard.press("Escape");

  // remove by x, undo
  await page.getByRole("button", { name: /「アニソンRemix」 を外す|「アニソンremix」 を外す/ }).click();
  check("search", "one click on x removes a condition", (await keys(page)).length === 2);
  await page.getByRole("button", { name: "元に戻す" }).click();
  check("search", "undo restores the removed condition in place", JSON.stringify(await keys(page)) === JSON.stringify(THREE));

  // 9 conditions stay one line and do not push the list
  await page.evaluate(() => window.__scn.nine());
  const lineH9 = (await page.locator("#line").boundingBox()).height;
  const top9 = await page.locator("#rows .row").first().boundingBox();
  check("search", "9 conditions: the line keeps one row's height", Math.abs(lineH9 - lineH3) < 2, { lineH3, lineH9 });
  check("search", "9 conditions: the list starts at the same y", Math.abs(top9.y - top3.y) < 2, { top3: top3.y, top9: top9.y });
  check("search", "9 conditions: overflow is said as 'ほか N件'", /ほか \d+件/.test(await page.locator(".t-more").innerText()));
  check("search", "opener is marked while OR is active", (await page.locator(".t-logic").innerText()).includes("どれか"));
  await page.locator(".t-logic").click();
  const sheetN = await page.locator("#sheet .c-row").count();
  check("search", "conditions sheet lists all 9", sheetN === 9);
  const k9 = await keys(page);
  const nAll = await page.evaluate((k) => window.__oracle({ keys: k, mode: "all" }), k9), nAny = await page.evaluate((k) => window.__oracle({ keys: k, mode: "any" }), k9);
  check("search", "join choices show counts from the contract", (await page.locator(".logic").innerText()).includes(nAny.toLocaleString("ja-JP")) && (await page.locator(".logic").innerText()).includes(`${nAll}曲`), { nAll, nAny });
  await page.getByRole("radio", { name: /すべて満たす/ }).check();
  check("search", "switching to all gives the contract count", (await count(page)) === nAll);
  await page.getByRole("checkbox", { name: /制作年がない曲に絞る/ }).check();
  const nUn = await page.evaluate((k) => window.__oracle({ keys: k, mode: "all", yearUnset: true }), k9);
  check("search", "yearUnset is an extra AND that excludes pending metadata", (await count(page)) === nUn, { got: await count(page), nUn });
  await page.keyboard.press("Escape");
  check("search", "Esc closes the sheet and returns focus to its opener", await page.evaluate(() => document.activeElement.dataset.act === "sheet"));

  check("data", "search never touches embedded metadata or paths", (await page.evaluate(() => window.__frozen())) === frozen0 && (await page.evaluate(() => window.__paths())) === paths0);
  // contradiction
  await open(page, "zero");
  const note = await page.locator("#notice").innerText();
  check("search", "two years with AND: the 0 is explained (one year per track)", /1曲に1つ/.test(note), note);
  const promised = Number((await page.getByRole("button", { name: /2015年だけ残す/ }).innerText()).match(/([\d,]+)曲/)[1].replace(/,/g, ""));
  await page.getByRole("button", { name: /2015年だけ残す/ }).click();
  check("search", "relaxing gives the promised count", (await count(page)) === promised && promised === await page.evaluate((k) => window.__oracle({ keys: k }), ["year:2015", TAG("日本人トラックメーカー")]));
  await open(page, "zero-proposal");
  check("search", "the year-OR proposal is labelled as not current behaviour", /未決の提案/.test(await page.locator("#notice").innerText()) && (await count(page)) > 0);
  await open(page, "unset");
  check("search", "yearUnset says how many pending tracks are left out", /読み込み中の\d+曲は含めていません/.test(await page.locator("#notice").innerText()));
  check("search", "no page errors", errors.length === 0, errors);
  await ctx.close();
}

// ============================================================ desktop: detail and editing
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  const errors = []; page.on("pageerror", (e) => errors.push(String(e)));
  await open(page, "three");
  const wTitle0 = await page.locator("#rows .row .row-main").first().evaluate((e) => e.getBoundingClientRect().width);
  await page.locator("#rows .row-main").first().click();
  check("detail", "opening a row focuses the track title", await page.evaluate(() => document.activeElement.id === "pTitle"));
  const wTitle1 = await page.locator("#rows .row .row-main").first().evaluate((e) => e.getBoundingClientRect().width);
  check("detail", "the list's title column stays wide (>= 85% of before, >= 560px)", wTitle1 >= wTitle0 * 0.85 && wTitle1 >= 560, { wTitle0, wTitle1 });
  check("detail", "the panel takes the dock's column (no third column)", (await page.locator(".dock").count()) === 0 && (await page.locator("#side .panel").count()) === 1);
  check("detail", "the add target stays visible in the panel head", /追加先\s*再生待ち/.test(await page.locator("#side .dest").innerText()));
  const layer1 = await page.locator("#side .p-body").evaluate((b) => [...b.childNodes].filter((n) => !(n.matches && n.matches("details"))).map((n) => n.textContent).join(" "));
  check("detail", "first layer has title, artist, duration, format, year and tags", /放課後シグナル/.test(layer1) && /ねこまたドライブ/.test(layer1) && /4:58/.test(layer1) && /MP3/.test(layer1) && /2015年/.test(layer1) && /Funkot/.test(layer1));
  check("detail", "first layer does not show tag origins", !/手動|ファイルと手動/.test(layer1));
  check("detail", "same-name file with different content is named, tags separate", /同じ名前の別のファイル/.test(layer1) && /タグは別々/.test(layer1));
  check("detail", "tags are text to read, not controls", (await page.locator("#side .chips.is-static button").count()) === 0);
  await page.getByText("ファイルとタグの出所").click();
  const tech = await page.locator("#side .tech").innerText();
  check("detail", "second layer has path, origins and year candidates", /D:\/Music/.test(tech) && /ファイルと手動|手動/.test(tech) && /録音日/.test(tech));
  await page.keyboard.press("Escape");
  check("detail", "Esc returns to the same row with the same conditions", await page.evaluate(() => document.activeElement.classList.contains("row-main") && document.activeElement.dataset.id === String(window.FKDATA.featured.signalMp3.id)) && JSON.stringify(await keys(page)) === JSON.stringify(THREE));
  // right-click menu opens the editor directly
  await page.locator("#rows .row-main").first().click({ button: "right" });
  check("detail", "right-click offers 'タグと年を編集' (secondary row action menu)", await page.getByRole("menuitem", { name: "タグと年を編集" }).isVisible());
  await page.keyboard.press("Escape");
  check("detail", "Esc closes the row menu and keeps the row focused", (await page.locator("#rowMenu").count()) === 0 && await page.evaluate(() => document.activeElement.classList.contains("row-main")));

  // single edit: + コール − Pop, save with Ctrl+Enter
  await page.locator("#rows .row-main").first().click();
  await page.getByRole("button", { name: "タグと年を編集" }).click();
  check("edit", "editing opens with focus in the one tag field", await page.evaluate(() => document.activeElement.id === "tagIn"));
  check("edit", "no per-tag remove buttons spread over the page: one toggle per tag", (await page.locator("#side .chip-btn").count()) === (await page.locator("#side .chip").count()));
  await page.keyboard.type("コール");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Pop を外す" }).click();
  const diff = await page.locator(".diff").innerText();
  check("edit", "the change line shows +コール and −Pop before saving", /保存する変更\s*2件/.test(diff) && /コール/.test(diff) && /Pop/.test(diff), diff);
  check("edit", "removing a file tag says the audio file is not rewritten", /音源ファイルは書き換えません/.test(diff));
  await page.keyboard.press("Control+Enter");
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  const req = await page.evaluate(() => window.__lastRequest);
  const sig = await page.evaluate(() => { const r = window.FKDATA.featured.signalMp3; return { path: r.path, hash: r.content_hash }; });
  check("edit", "request has frozen target, revision and a patch (not a replacement)", req.targets.length === 1 && req.targets[0].path === sig.path && req.targets[0].expected_hash === sig.hash && /^r\d+$/.test(req.expected_revision) && JSON.stringify(req.patch) === JSON.stringify({ add: ["コール"], remove: ["Pop"] }), req);
  const st1 = await page.evaluate(() => window.FKSERVICE.stateOf(window.FKDATA.featured.signalMp3.content_hash));
  check("edit", "after save: コール added, Pop suppressed (file value kept in the file)", st1.effective.some((e) => e.value === "コール") && !st1.effective.some((e) => e.key === "tag:pop") && st1.manual.suppressed_auto_tags.includes("Pop"));
  check("edit", "save success is announced with what changed", /保存しました/.test(await page.locator("#toast").innerText()));
  check("edit", "after save the panel is back on the same track's detail", await page.evaluate(() => document.activeElement.id === "pTitle" && window.__st.panel.id === window.FKDATA.featured.signalMp3.id));
  // restore via 外したファイルのタグ
  await page.getByRole("button", { name: "タグと年を編集" }).click();
  await page.getByText(/外したファイルのタグ 1件/).click();
  await page.getByRole("button", { name: "Pop を戻す" }).click();
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  const st2 = await page.evaluate(() => window.FKSERVICE.stateOf(window.FKDATA.featured.signalMp3.content_hash));
  check("edit", "a suppressed file tag is restored by an explicit add", st2.effective.some((e) => e.key === "tag:pop") && !st2.manual.suppressed_auto_tags.includes("Pop"));
  // discard and undo
  await page.getByRole("button", { name: "タグと年を編集" }).click();
  await page.keyboard.type("夜"); await page.keyboard.press("Escape"); // closes suggestions
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  check("edit", "Esc discards the draft but offers 戻す", /下書きを破棄/.test(await page.locator("#toast").innerText()));
  await page.getByRole("button", { name: "戻す" }).click();
  check("edit", "戻す brings the draft back", /夜/.test(await page.locator(".diff").innerText()));
  await page.keyboard.press("Escape");

  // too long, 128 tags
  await open(page, "edit-many");
  await page.locator("#tagIn").fill("あ".repeat(129));
  check("edit", "a 129-character tag is refused with the limit", /128文字まで/.test(await page.locator(".e-msg").innerText()));
  await page.locator("#tagIn").fill("");
  const chipsShown = await page.locator("#side .chips .chip").count();
  check("edit", "114 tags: the editor shows at most 24 plus changes at first", chipsShown <= 26, chipsShown);
  await page.locator("#tagIn").fill("Retro");
  const found = await page.locator("#side .chips .chip").allInnerTexts();
  check("edit", "the same field filters the 114 tags", found.length > 0 && found.every((t) => t.includes("Retro")), found);
  await page.locator("#tagIn").fill("");
  await page.getByRole("button", { name: /変更だけ/ }).click();
  check("edit", "'変更だけ' shows only pending changes", (await page.locator("#side .chips .chip").count()) === 2);
  await page.getByRole("button", { name: /すべて 114/ }).click();
  for (let i = 0; i < 14; i++) { await page.locator("#tagIn").fill(`新タグ${i}`); await page.keyboard.press("Enter"); }
  await page.locator("#tagIn").fill("新タグX"); await page.keyboard.press("Enter");
  check("edit", "the 128-tag limit blocks the next add with a reason", /128件まで/.test(await page.locator(".e-msg").innerText()));

  // year
  await open(page, "edit-year");
  check("edit", "a conflicting file year explains that auto gives no year", /食い違う/.test(await page.locator("#side .y-box").innerText()));
  await page.getByRole("button", { name: /録音日 2015/ }).click();
  check("edit", "choosing a candidate sets the year; change line shows old → new", /年なし（候補が食い違い） → 2015年（指定）/.test(await page.locator(".diff").innerText()));
  await page.locator("#yIn").fill("2031");
  check("edit", "a future year is refused", /未来の年/.test(await page.locator(".y-err").innerText()));
  await page.locator("#yIn").fill("2015");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  check("edit", "year save sends year_change set", JSON.stringify((await page.evaluate(() => window.__lastRequest)).patch.year_change) === JSON.stringify({ mode: "set", value: 2015 }));

  // failure states
  await open(page, "fail");
  const man0 = await page.evaluate(() => JSON.stringify(window.FKDATA.manual[window.FKDATA.featured.signalMp3.content_hash]));
  check("safety", "persist_failed keeps the draft and writes nothing", /保存できませんでした/.test(await page.locator(".banner").innerText()) && /保存する変更\s*2件/.test(await page.locator(".diff").innerText()) && man0 === JSON.stringify({ year: { mode: "auto" }, manual_additions: ["アニソンremix", "Pop"], suppressed_auto_tags: [] }));
  await page.locator(".banner").getByRole("button", { name: "もう一度保存" }).click();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  check("safety", "retry after persist_failed saves", /保存しました/.test(await page.locator("#toast").innerText()));
  await open(page, "busy");
  check("safety", "busy keeps the draft and offers retry", /別の保存/.test(await page.locator(".banner").innerText()) && await page.locator(".banner").getByRole("button", { name: "もう一度保存" }).isVisible());
  await open(page, "stale");
  check("safety", "stale_revision blocks Save until reload", await page.getByRole("button", { name: "保存", exact: true }).isDisabled());
  const rev0 = (await page.evaluate(() => window.__lastRequest)).expected_revision;
  await page.getByRole("button", { name: "最新を読み込む" }).click();
  check("safety", "reload shows what changed elsewhere and keeps the draft", /要確認/.test(await page.locator(".banner").innerText()) && /保存する変更\s*2件/.test(await page.locator(".diff").innerText()));
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  const rev1 = (await page.evaluate(() => window.__lastRequest)).expected_revision;
  const st3 = await page.evaluate(() => window.FKSERVICE.stateOf(window.FKDATA.featured.signalMp3.content_hash));
  check("safety", "save after reload uses the new revision and keeps the other change", rev1 !== rev0 && st3.effective.some((e) => e.value === "要確認") && st3.effective.some((e) => e.value === "コール"));
  await open(page, "identity");
  const idState = await page.evaluate(() => { const F = window.FKDATA.featured.signalMp3; return { newHash: F.content_hash, manNew: window.FKDATA.manual[F.content_hash], manOld: window.FKDATA.manual[F.content_hash.replace(/-new$/, "")] }; });
  check("safety", "identity_changed blocks Save and applies nothing to either file", await page.getByRole("button", { name: "保存", exact: true }).isDisabled() && /内容が変わりました/.test(await page.locator(".banner").innerText()) && idState.manNew.manual_additions.length === 0 && !idState.manOld.manual_additions.includes("コール"));
  await page.getByRole("button", { name: "閉じて最新を見る" }).click();
  check("safety", "after identity_changed the row stays in the list for return", await page.evaluate(() => window.__results().includes(window.FKDATA.featured.signalMp3.id)));
  await open(page, "readonly");
  check("safety", "store_read_only stops editing with a reason", /読み取り専用/.test(await page.locator(".banner").innerText()) && await page.getByRole("button", { name: "保存", exact: true }).isDisabled() && await page.locator("#tagIn").isDisabled());

  // batch
  await open(page, "batch");
  const bt = await page.evaluate(() => window.__st.panel.ses.targets.map((t) => t.id));
  check("batch", "hidden selection and unresolved identity are left out, with the reason", /除いた 1曲/.test(await page.locator(".targets summary").innerText()) && bt.length === 4);
  check("batch", "copies count once: 4 tracks, 3 stored records", /保存されるデータ 3件/.test(await page.locator(".targets summary").innerText()));
  await page.evaluate(() => { window.__st.keys = []; });
  check("batch", "targets stay fixed when the search changes", JSON.stringify(await page.evaluate(() => window.__st.panel.ses.targets.map((t) => t.id))) === JSON.stringify(bt));
  check("batch", "year starts as '変えない'", /制作年/.test(await page.locator("#side").innerText()) && (await page.evaluate(() => window.__st.panel.ses.draft.year)) === null);
  await page.getByRole("button", { name: /Pop（1\/4曲）の変え方を選ぶ/ }).click();
  check("batch", "a mixed tag opens a menu: all / remove from all / keep", await page.getByRole("menuitem", { name: /全曲に付ける/ }).isVisible() && await page.getByRole("menuitem", { name: /全曲から外す/ }).isVisible());
  await page.getByRole("menuitem", { name: /全曲に付ける/ }).click();
  check("batch", "the change line says how many tracks gain it", /Pop\s*あと3曲に/.test(await page.locator(".diff").innerText()));
  await page.getByRole("button", { name: /4曲に保存/ }).click();
  await page.waitForFunction(() => !window.__st.panel);
  const breq = await page.evaluate(() => window.__lastRequest), bres = await page.evaluate(() => window.__lastResult);
  check("batch", "batch request: 4 frozen targets, add Pop", breq.targets.length === 4 && JSON.stringify(breq.patch) === JSON.stringify({ add: ["Pop"], remove: [] }));
  check("batch", "changed counts stored records (hashes), not rows", bres.changed + bres.no_op === 3, bres);
  const copyB = await page.evaluate(() => window.FKSERVICE.stateOf(window.FKDATA.featured.copyB.content_hash).effective.some((e) => e.key === "tag:pop"));
  check("batch", "the copy shares the saved tag", copyB);
  await open(page, "noop");
  check("batch", "no-op has its own notice", /変更はありませんでした/.test(await page.locator("#toast").innerText()));
  check("detail", "no page errors", errors.length === 0, errors);
  await ctx.close();
}

// frozen-metadata check across the whole save matrix in one page
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  await open(page, "base");
  const f0 = await page.evaluate(() => window.__frozen());
  for (const s of ["saved", "saved-out", "batch-changes"]) await page.evaluate((s) => window.__scn[s](), s);
  await page.evaluate(async () => { await window.__scn.saved(); });
  const f1 = await page.evaluate(() => window.__frozen());
  check("data", "after several saves, embedded metadata (genres, candidates) is unchanged", f0 === f1);
  await ctx.close();
}

// ============================================================ accessibility names, all states
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  const missing = [];
  for (const s of ["type-2015", "three", "nine-sheet", "zero", "detail-tech", "edit", "edit-year", "edit-many", "batch-menu", "stale", "identity", "readonly"]) {
    await open(page, s);
    const m = await page.evaluate(() => [...document.querySelectorAll("#app button, #app input, #app [role=option], #app [role=menuitem], #app summary, #rowMenu button")].filter((e) => e.offsetParent || e.getClientRects().length).filter((e) => {
      const lab = e.getAttribute("aria-label") || (e.labels && [...e.labels].map((l) => l.textContent).join("")) || e.textContent;
      return !lab || !lab.trim();
    }).map((e) => e.outerHTML.slice(0, 80)));
    if (m.length) missing.push({ s, m });
  }
  check("a11y", "every visible control has an accessible name (12 states)", missing.length === 0, missing);
  await open(page, "edit");
  const tabStops = [];
  await page.locator("#tagIn").focus();
  for (let i = 0; i < 14; i++) { await page.keyboard.press("Tab"); tabStops.push(await page.evaluate(() => document.activeElement.getAttribute("aria-label") || document.activeElement.textContent.trim().slice(0, 20))); }
  check("a11y", "keyboard order in the editor reaches chips, year and Save", tabStops.some((t) => /Pop/.test(t)) && tabStops.some((t) => /変える/.test(t)) && tabStops.some((t) => t === "保存"), tabStops);
  await ctx.close();
}

// ============================================================ narrow / touch
{
  const ctx = await browser.newContext({ viewport: { width: 412, height: 915 }, hasTouch: true, isMobile: true });
  const page = await ctx.newPage();
  const errors = []; page.on("pageerror", (e) => errors.push(String(e)));
  const small = [], over = [];
  for (const s of ["base", "type-2015", "three", "nine-sheet", "zero", "detail", "detail-tech", "detail-many-all", "edit", "edit-year", "edit-many", "batch-menu", "batch-changes", "stale", "identity"]) {
    await open(page, s);
    const r = await page.evaluate(() => {
      const bad = [...document.querySelectorAll("#app button, #app input:not([type=checkbox]):not([type=radio]), #app [role=option], #app summary, #rowMenu button")]
        .filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== "hidden")
        .map((e) => ({ e, b: e.getBoundingClientRect() }))
        .filter(({ e, b }) => b.width && (b.height < 43.5 || (b.width < 43.5 && !e.closest(".chips"))))
        .filter(({ e }) => !e.closest(".terms-btn") || e.classList.contains("terms-btn"))
        .map(({ e, b }) => `${(e.getAttribute("aria-label") || e.textContent).trim().slice(0, 24)} ${Math.round(b.width)}x${Math.round(b.height)}`);
      return { bad, over: document.documentElement.scrollWidth - window.innerWidth };
    });
    if (r.bad.length) small.push({ s, bad: r.bad });
    if (r.over > 0) over.push({ s, over: r.over });
  }
  check("touch", "touch targets are at least 44px (15 states)", small.length === 0, small);
  check("touch", "no horizontal overflow at 412px (15 states)", over.length === 0, over);

  // narrow flow: search -> detail -> edit -> save -> same list position and row
  await open(page, "three");
  await page.locator("#results").evaluate((e) => (e.scrollTop = 400));
  const sc0 = await page.locator("#results").evaluate((e) => e.scrollTop);
  const row = page.locator("#rows .row-main").nth(7);
  const rid = await row.getAttribute("data-id");
  await row.tap();
  check("touch", "narrow detail is full screen", await page.locator("#side").evaluate((e) => { const b = e.getBoundingClientRect(); return b.width === window.innerWidth && b.top === 0; }));
  await page.getByRole("button", { name: "タグと年を編集" }).tap();
  await page.locator("#tagIn").fill("夜");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "保存", exact: true }).tap();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  await page.getByRole("button", { name: /曲の一覧に戻る/ }).tap();
  const sc1 = await page.locator("#results").evaluate((e) => e.scrollTop);
  check("touch", "back from detail/edit/save returns to the same row and scroll position", Math.abs(sc1 - sc0) < 80 && await page.evaluate((id) => document.activeElement.dataset.id === id, rid), { sc0, sc1 });
  // the conditions on a phone: one line, one tap to the sheet, remove there
  await open(page, "three");
  check("touch", "narrow condition line is one button with the whole sentence as its name", /条件 3件：2015年/.test(await page.locator(".terms-btn").getAttribute("aria-label")));
  await page.locator(".terms-btn").tap();
  await page.getByRole("button", { name: /2015年 を外す/ }).tap();
  check("touch", "removing on a phone takes two taps (line → x)", (await keys(page)).length === 2);
  check("touch", "no page errors", errors.length === 0, errors);
  await ctx.close();
}

// ============================================================ short height and 200% text
{
  const ctx = await browser.newContext({ viewport: { width: 412, height: 560 }, hasTouch: true, isMobile: true });
  const page = await ctx.newPage();
  for (const s of ["edit", "edit-typing", "stale", "batch-changes", "edit-year"]) {
    await open(page, s);
    const save = await page.getByRole("button", { name: /保存|曲に保存/ }).last().boundingBox();
    check("short", `${s}: Save is on screen at 412x560`, save && save.y >= 0 && save.y + save.height <= 560, save);
  }
  await open(page, "type-2015");
  const sg = await page.locator("#suggest").boundingBox();
  check("short", "suggestions fit above a 560px keyboard-shortened viewport", sg.y + sg.height <= 560, sg);
  await ctx.close();
  for (const vp of [{ width: 412, height: 915, touch: true }, { width: 1280, height: 900 }]) {
    const c2 = await browser.newContext({ viewport: { width: vp.width, height: vp.height }, hasTouch: !!vp.touch, isMobile: !!vp.touch });
    const p2 = await c2.newPage();
    for (const s of ["three", "nine-sheet", "detail", "edit", "batch-changes", "stale-reloaded"]) {
      await open(p2, s);
      await p2.evaluate(() => { document.documentElement.style.fontSize = "200%"; document.body.style.fontSize = "30px"; window.dispatchEvent(new Event("resize")); });
      await p2.waitForTimeout(50);
      const r = await p2.evaluate(() => {
        const over = document.documentElement.scrollWidth - window.innerWidth;
        const save = [...document.querySelectorAll("[data-act=save]")].pop();
        const b = save && save.getBoundingClientRect();
        return { over, saveOk: !save || (b.bottom <= window.innerHeight && b.top >= 0) };
      });
      check("text200", `${vp.width}px ${s}: no horizontal overflow, Save reachable`, r.over <= 0 && r.saveOk, r);
    }
    await c2.close();
  }
}

await browser.close();
const failed = results.filter((r) => !r.ok);
writeFileSync(join(here, "verify-result.json"), JSON.stringify({ passed: results.length - failed.length, total: results.length, results }, null, 1));
console.log(`${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);

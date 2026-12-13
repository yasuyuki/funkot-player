// node verify.mjs <path-to-playwright>
// Drives the prototype with real mouse, keyboard and touch input. Expected counts are
// computed in the page straight from FKSERVICE.stateOf (not from the prototype's own index
// or filter), so the check is independent of the code under test. Writes verify-result.json.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { writeFileSync } from "node:fs";
import { enlargeText, clippedText, reachable } from "./textzoom.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[2]);
const url = (s = "base", extra = "") => `${pathToFileURL(join(here, "index.html")).href}?s=${s}&fast=1${extra}`;
const results = [];
const check = (area, name, ok, detail) => { results.push({ area, name, ok: !!ok, ...(detail !== undefined ? { detail } : {}) }); if (!ok) console.log("FAIL", area, name, JSON.stringify(detail)); };

// in-page oracle: the #199 search contract (2026-12-13), from service states only.
// Years join with OR (a track has one year); mode all ANDs that with every tag, mode any ORs
// years and tags; text and yearUnset are always an extra AND. Callers pass only active conditions.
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
      const years = keys.filter((k) => k.startsWith("year:")), tags = keys.filter((k) => !k.startsWith("year:"));
      if (keys.length) {
        const y = years.some((k) => ks.has(k));
        if (f.mode === "any" ? !(y || tags.some((k) => ks.has(k))) : (years.length && !y) || !tags.every((k) => ks.has(k))) continue;
      }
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
  check("search", "no AND/OR, pause or NOT control by default", (await page.getByRole("radio").count()) === 0 && (await page.getByText(/一時停止|これ以外|休止/).count()) === 0 && (await page.getByRole("button", { name: /を止める/ }).count()) === 0);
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
  const fb3 = await page.locator('[data-fb="query"]').boundingBox(), q3 = await page.locator("#q").boundingBox();
  check("feedback", "adding a condition says so right under the entry, not in a corner toast", fb3 && fb3.y - (q3.y + q3.height) < 120 && /を条件に足しました/.test(await page.locator('[data-fb="query"]').innerText()) && (await page.locator(".toast").count()) === 0, { fb3, q3 });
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
  check("feedback", "removing shows the result and 元に戻す next to the line", /を外しました/.test(await page.locator('[data-fb="query"]').innerText()));
  await page.locator('[data-fb="query"]').getByRole("button", { name: "元に戻す" }).click();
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
  await page.getByRole("checkbox", { name: /制作年がない曲に絞る/ }).uncheck();
  await page.keyboard.press("Escape");
  check("search", "Esc closes the sheet and returns focus to its opener", await page.evaluate(() => document.activeElement.dataset.act === "sheet"));

  check("data", "search never touches embedded metadata or paths", (await page.evaluate(() => window.__frozen())) === frozen0 && (await page.evaluate(() => window.__paths())) === paths0);
  // several years: OR inside the years, AND with the tags (decision 1)
  await open(page, "years-or");
  const kYO = await keys(page);
  const nYO = await page.evaluate((k) => window.__oracle({ keys: k, mode: "all" }), kYO);
  const n15 = await page.evaluate((k) => window.__oracle({ keys: k.filter((x) => x !== "year:2016") }), kYO), n16 = await page.evaluate((k) => window.__oracle({ keys: k.filter((x) => x !== "year:2015") }), kYO);
  check("years", "2015 or 2016, and both tags: count = 2015 part + 2016 part (contract)", (await count(page)) === nYO && nYO === n15 + n16 && nYO > 0, { got: await count(page), nYO, n15, n16 });
  check("years", "the line joins years with または and tags with かつ", /2015年\s*または\s*2016年\s*かつ/.test(await page.locator("#line .terms").innerText()), await page.locator("#line .terms").innerText());
  check("years", "the count line says years are 'どれか1つ'", /制作年はどれか1つ/.test(await page.locator("#resultsBar").innerText()));
  await page.locator(".t-logic").click();
  await page.getByRole("radio", { name: /どれか1つ/ }).check();
  const nYOany = await page.evaluate((k) => window.__oracle({ keys: k, mode: "any" }), kYO);
  check("years", "global 'どれか1つ' ORs years and tags (contract)", (await count(page)) === nYOany, { got: await count(page), nYOany });
  check("feedback", "changing the join reports the new count inside the sheet", /つなぎ方を「どれか1つ」にしました/.test(await page.locator('#sheet [data-fb="sheet"]').innerText()));
  // pause and resume (decision 2)
  await open(page, "years-or-sheet");
  const order0 = await page.locator("#sheet .c-row").evaluateAll((els) => els.map((e) => e.dataset.k));
  const p2016 = page.getByRole("button", { name: /^2016年 を止める/ });
  const promisedPause = Number((await p2016.getAttribute("aria-label")).match(/止めると([\d,]+)曲/)[1].replace(/,/g, ""));
  await p2016.click();
  const nP = await page.evaluate((k) => window.__oracle({ keys: k.filter((x) => x !== "year:2016") }), kYO);
  check("pause", "a paused year leaves the result and the promised count is right", (await count(page)) === nP && promisedPause === nP, { got: await count(page), nP, promisedPause });
  check("pause", "pausing keeps the condition, its value and its place", JSON.stringify(await keys(page)) === JSON.stringify(kYO) && JSON.stringify(await page.locator("#sheet .c-row").evaluateAll((els) => els.map((e) => e.dataset.k))) === JSON.stringify(order0));
  check("pause", "the sheet marks it 止めています; the line counts it", /止めています/.test(await page.locator('#sheet .c-row[data-k="year:2016"]').innerText()) && /止めている1/.test(await page.locator(".t-logic").innerText()));
  check("pause", "focus stays on the toggled control (now 再開)", await page.evaluate(() => document.activeElement.classList.contains("c-pause") && document.activeElement.getAttribute("aria-pressed") === "true"));
  // change another condition while one is paused, then resume
  await page.getByRole("button", { name: /^「アニソンremix」 を止める|^「アニソンRemix」 を止める/ }).click();
  const nP2 = await page.evaluate((k) => window.__oracle({ keys: k.filter((x) => x !== "year:2016" && x !== "tag:アニソンremix") }), kYO);
  check("pause", "two paused conditions: neither counts (contract)", (await count(page)) === nP2, { got: await count(page), nP2 });
  await page.getByRole("button", { name: /^2016年 を再開する/ }).click();
  await page.getByRole("button", { name: /^「アニソンremix」 を再開する|^「アニソンRemix」 を再開する/ }).click();
  check("pause", "resuming both gives the original result back", (await count(page)) === nYO && JSON.stringify(await keys(page)) === JSON.stringify(kYO));
  // a paused text condition and a paused yearUnset
  await open(page, "paused");
  const visibleTerms = await page.locator("#line .term").evaluateAll((els) => els.map((e) => e.dataset.k));
  check("pause", "the everyday line hides paused terms (they are listed in the sheet)", !visibleTerms.includes("year:2016") && visibleTerms.includes("year:2015"));
  // zero results: why, and fixes that keep the condition (pause) or change the join
  await open(page, "zero");
  const kZ = await keys(page);
  const note = await page.locator("#notice").innerText();
  check("zero", "0 results offer to pause a condition, with the count it gives", /を止める/.test(note) && (await page.locator("#notice .n-acts button").count()) >= 1, note);
  const zBtn = page.locator("#notice .n-acts button").first();
  const zK = await zBtn.getAttribute("data-k");
  const promisedZ = Number((await zBtn.innerText()).match(/([\d,]+)曲/)[1].replace(/,/g, ""));
  await zBtn.click();
  check("zero", "the pause fix gives the promised count and keeps the condition for later", (await count(page)) === promisedZ && promisedZ === await page.evaluate(({ k, z }) => window.__oracle({ keys: k.filter((x) => x !== z) }), { k: kZ, z: zK }) && JSON.stringify(await keys(page)) === JSON.stringify(kZ), { promisedZ, zK });
  await open(page, "zero-unset");
  const nzu = await page.locator("#notice").innerText();
  check("zero", "yearUnset with a year: the 0 is explained, not silently dropped", (await count(page)) === 0 && /同時には満たせません/.test(nzu) && (await page.evaluate(() => window.__st.yearUnset)) === true, nzu);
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
  // add to the queue from the detail: the result appears under the button
  const addBtn = page.locator("#side").getByRole("button", { name: "再生待ちに追加" });
  await addBtn.click();
  const ab = await addBtn.boundingBox(), af = await page.locator('#side [data-fb="detail"]').boundingBox();
  check("feedback", "detail 再生待ちに追加: the result is right under the button and names the position", af && af.y - (ab.y + ab.height) < 40 && Math.abs(af.x - ab.x) < 200 && /再生待ちの\d+曲目/.test(await page.locator('#side [data-fb="detail"]').innerText()), { ab, af });
  check("feedback", "focus stays on the button after adding", await page.evaluate(() => document.activeElement.dataset.act === "addQueue"));
  // the detail is 384px and can be widened by keyboard and by drag, keeping the list readable
  const side0 = (await page.locator("#side").boundingBox()).width;
  const sp = page.getByRole("separator", { name: "曲の詳細の幅" });
  check("width", "the detail opens at about 384px", Math.abs(side0 - 384) <= 2, side0);
  await sp.focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowLeft");
  const side1 = (await page.locator("#side").boundingBox()).width;
  check("width", "← widens the detail by 16px per press (keyboard)", Math.abs(side1 - (side0 + 64)) <= 2 && Number(await sp.getAttribute("aria-valuenow")) === Math.round(side1), { side1 });
  await page.keyboard.press("End");
  const sideMax = (await page.locator("#side").boundingBox()).width;
  const titleAtMax = await page.locator("#rows .row .r-title").first().evaluate((e) => e.parentElement.getBoundingClientRect().width);
  check("width", "End stops where the list keeps its readable width (title column >= 360px)", sideMax <= 1280 - 640 + 2 && titleAtMax >= 360, { sideMax, titleAtMax });
  await page.keyboard.press("Home");
  check("width", "Home goes to the narrowest detail", Math.abs((await page.locator("#side").boundingBox()).width - 320) <= 2);
  await page.keyboard.press("Enter");
  const sb = await sp.boundingBox();
  await page.mouse.move(sb.x + sb.width / 2, sb.y + 200); await page.mouse.down(); await page.mouse.move(sb.x + sb.width / 2 - 150, sb.y + 200, { steps: 6 }); await page.mouse.up();
  const side2 = (await page.locator("#side").boundingBox()).width;
  check("width", "dragging the edge 150px left widens the detail by 150px", Math.abs(side2 - (384 + 150)) <= 3, side2);
  await page.locator("#rows .row-main").nth(3).click();
  check("width", "the chosen width stays while moving between tracks", Math.abs((await page.locator("#side").boundingBox()).width - side2) <= 1);
  await page.locator("#rows .row-main").first().click();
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
  const sfb = await page.locator('#side [data-fb="detail"]').boundingBox(), ptitle = await page.locator("#pTitle").boundingBox();
  check("feedback", "save success is shown in the track's detail, with what changed", /保存しました：\+コール −Pop/.test(await page.locator('#side [data-fb="detail"]').innerText()) && sfb.y - ptitle.y < 600, { sfb });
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
  await page.keyboard.type("夜"); await page.keyboard.press("Enter");
  const drafted = await page.evaluate(() => [...window.__st.panel.ses.draft.add.values()]);
  await page.keyboard.press("Escape");
  check("edit", "Esc discards the draft and says nothing was saved, next to the edit button", /下書き（1件の変更）を破棄しました。何も保存していません/.test(await page.locator('#side [data-fb="detail"]').innerText()));
  await page.getByRole("button", { name: "下書きに戻る" }).click();
  check("edit", "下書きに戻る brings the draft back", drafted.length === 1 && (await page.locator(".diff").innerText()).includes(drafted[0]), drafted);
  await page.keyboard.press("Escape");

  // #199 B: a partial match must not become a new tag by Enter
  await open(page, "edit-typing");
  await page.locator("#tagIn").fill("");
  await page.locator("#tagIn").focus();
  await page.keyboard.type("コー");
  const optsB = await page.locator("#tagSug [role=option]").evaluateAll((els) => els.map((e) => ({ kind: e.dataset.kind, name: e.getAttribute("aria-label"), active: e.classList.contains("is-active") })));
  check("newtag", "「コー」: existing tags come first, 新しく作る is last and not preselected", optsB[0]?.kind === "lib" && optsB[optsB.length - 1]?.kind === "new" && !optsB[optsB.length - 1].active, optsB);
  const before = await page.evaluate(() => JSON.stringify([...window.__st.panel.ses.draft.add.keys()]));
  await page.keyboard.press("Enter");
  const addedB = await page.evaluate(() => [...window.__st.panel.ses.draft.add.values()]);
  check("newtag", "Enter on 「コー」 takes an existing tag, never creates 「コー」", !addedB.includes("コー") && addedB.length === JSON.parse(before).length + 1, { addedB });
  await page.keyboard.type("コー");
  const nOpt = await page.locator("#tagSug [role=option]").count();
  for (let i = 0; i < nOpt; i++) { if (await page.locator("#tagSug .sg.is-active").getAttribute("data-kind") === "new") break; await page.keyboard.press("ArrowDown"); }
  check("newtag", "the new-tag option says it is a new, separate tag", /新しいタグ「コー」を作って追加/.test(await page.locator("#tagSug .sg.is-active").getAttribute("aria-label")));
  await page.keyboard.press("Enter");
  check("newtag", "choosing 新しく作る explicitly creates 「コー」", (await page.evaluate(() => [...window.__st.panel.ses.draft.add.values()])).includes("コー"));
  check("feedback", "the add is confirmed next to the tag field as a draft", /「コー」を新しいタグとして追加する予定にしました/.test(await page.locator(".e-note").innerText()));
  // IME composition: Enter that confirms a conversion does nothing to the tags
  await page.locator("#tagIn").fill("こー");
  const n0 = await page.evaluate(() => window.__st.panel.ses.draft.add.size);
  await page.locator("#tagIn").evaluate((el) => el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true })));
  check("newtag", "Enter during IME composition adds nothing", (await page.evaluate(() => window.__st.panel.ses.draft.add.size)) === n0);
  // Enter with the list closed: the text is not added; the choices come back
  await page.locator("#tagIn").fill("コー"); await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  check("newtag", "Enter with the list closed reopens the choices instead of adding", (await page.evaluate(() => window.__st.panel.ses.draft.add.size)) === n0 && (await page.locator("#tagSug [role=option]").count()) > 0);
  // ASCII case is one tag; near spellings stay separate options
  await page.locator("#tagIn").fill("pop");
  const popOpts = await page.locator("#tagSug [role=option]").evaluateAll((els) => els.map((e) => e.dataset.kind + ":" + e.getAttribute("aria-label")));
  check("newtag", "「pop」 matches the existing Pop and offers no new 「pop」", !popOpts.some((o) => o.startsWith("new:")) && popOpts.some((o) => /^lib:pop、/i.test(o)), popOpts);
  await page.locator("#tagIn").fill("日本人トラックメ");
  const nearOpts = await page.locator("#tagSug [role=option]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label")));
  check("newtag", "メーカー / メイカー are listed side by side, not merged", nearOpts.some((o) => o.startsWith("日本人トラックメーカー")) && nearOpts.some((o) => o.startsWith("日本人トラックメイカー")), nearOpts);
  // only tags already on the track match: nothing preselected, Enter adds nothing
  await page.locator("#tagIn").fill("日本人トラックメーカ");
  const onlyHas = await page.locator("#tagSug .sg.is-active").count();
  await page.keyboard.press("Enter");
  check("newtag", "when only attached tags match, nothing is preselected and Enter creates nothing", onlyHas === 0 && !(await page.evaluate(() => [...window.__st.panel.ses.draft.add.values()])).includes("日本人トラックメーカ"), await page.locator("#tagSug [role=option]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label"))));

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
  const bnr = await page.locator(".banner").boundingBox(), sv = await page.getByRole("button", { name: "保存", exact: true }).boundingBox();
  check("feedback", "a save failure is shown next to Save (inside the save area)", (await page.locator(".p-foot .banner").count()) === 1 && sv.y - (bnr.y + bnr.height) < 260, { bnr, sv });
  await page.locator(".banner").getByRole("button", { name: "もう一度保存" }).click();
  await page.waitForFunction(() => window.__st.panel?.kind === "detail");
  check("safety", "retry after persist_failed saves", /保存しました/.test(await page.locator('#side [data-fb="detail"]').innerText()));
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
  check("feedback", "batch save result is shown on the row the batch started from", /保存しました：\+Pop（4曲・データ \d件）/.test(await page.locator('#rows [data-fb="row"]').innerText()));
  await open(page, "noop");
  check("batch", "no-op has its own notice", /変更はありませんでした/.test(await page.locator('#rows [data-fb="row"]').innerText()));
  // add to the queue from a row: the result is drawn in that row
  await open(page, "three");
  const rb = page.locator("#rows .r-add").nth(2);
  const rid2 = await rb.getAttribute("data-id");
  await rb.click();
  check("feedback", "row + : the result appears inside the same row", /再生待ちの\d+曲目/.test(await page.locator(`#rows .row[data-id="${rid2}"] [data-fb="row"]`).innerText()) && await page.evaluate(() => document.activeElement.classList.contains("r-add")));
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
}

// ============================================================ 200% text (#199 A)
// The px font sizes are doubled (textzoom.mjs) and every visible text run is checked against the
// boxes that could cut it. Then the controls the review named are clicked and tabbed to for real.
{
  const STATES = ["three", "nine-sheet", "paused", "zero", "zero-unset", "detail", "detail-long", "detail-many-all", "queued-detail", "edit", "edit-typing", "edit-year", "edit-many", "batch-changes", "batch-menu", "fail", "stale-reloaded", "identity", "readonly"];
  for (const vp of [{ width: 412, height: 915, touch: true }, { width: 1280, height: 900 }]) {
    const c2 = await browser.newContext({ viewport: { width: vp.width, height: vp.height }, hasTouch: !!vp.touch, isMobile: !!vp.touch });
    const p2 = await c2.newPage();
    const bad = [];
    for (const s of STATES) {
      await open(p2, s);
      await enlargeText(p2, 2);
      const clipped = await clippedText(p2);
      const over = await p2.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (clipped.length || over > 0) bad.push({ s, over, clipped: clipped.slice(0, 4) });
    }
    check("text200", `${vp.width}px: no clipped, covered or off-screen text in ${STATES.length} states`, bad.length === 0, bad);
    // the named controls, used for real at 200%
    await open(p2, "detail"); await enlargeText(p2, 2);
    const add = p2.locator("#side").getByRole("button", { name: "再生待ちに追加" });
    const ra = await reachable(p2, add);
    await add.click();
    check("text200", `${vp.width}px: detail 再生待ちに追加 is whole, on top, and works`, ra.inside && ra.onTop && /再生待ちの\d+曲目/.test(await p2.locator('[data-fb="detail"]').innerText()), ra);
    await open(p2, "edit"); await enlargeText(p2, 2);
    const chg = p2.getByRole("button", { name: "変える" });
    const rc = await reachable(p2, chg);
    await chg.click();
    check("text200", `${vp.width}px: tag editor 変える is whole, on top, and opens the year choices`, rc.inside && rc.onTop && (await p2.locator(".y-box").count()) === 1, rc);
    const save = p2.getByRole("button", { name: "保存", exact: true });
    const rs = await reachable(p2, save);
    check("text200", `${vp.width}px: Save is whole and on top`, rs.inside && rs.onTop, rs);
    await open(p2, "nine-sheet"); await enlargeText(p2, 2);
    const rows = await p2.locator("#sheet .c-row").count();
    let allOk = true; const det = [];
    for (let i = 0; i < rows; i++) {
      const pb = p2.locator("#sheet .c-row").nth(i).locator(".c-pause");
      const r = await reachable(p2, pb);
      const val = await p2.locator("#sheet .c-row").nth(i).locator(".c-val").evaluate((e) => e.scrollWidth <= e.clientWidth + 1);
      if (!r.inside || !r.onTop || !val) { allOk = false; det.push({ i, r, val }); }
    }
    check("text200", `${vp.width}px: all 9 conditions read whole and each 止める is reachable`, rows === 9 && allOk, det);
    // keyboard: Tab from the sheet heading reaches every 止める and the show button
    await p2.locator("#sheetTitle").focus();
    const seen = new Set();
    for (let i = 0; i < 40; i++) { await p2.keyboard.press("Tab"); const t = await p2.evaluate(() => document.activeElement.getAttribute("aria-label") || document.activeElement.textContent.trim()); seen.add(t); if (/曲を見る$/.test(t)) break; }
    const pauses = [...seen].filter((t) => /を止める/.test(t)).length;
    check("text200", `${vp.width}px: Tab reaches all 9 止める and 「N曲を見る」`, pauses === 9 && [...seen].some((t) => /曲を見る$/.test(t)), [...seen].slice(0, 30));
    const done = p2.locator("#sheet [data-act=sheetDone]");
    const rd = await reachable(p2, done);
    check("text200", `${vp.width}px: 「N曲を見る」 stays on screen while the sheet scrolls`, rd.inside && rd.onTop, rd);
    await c2.close();
  }
}

await browser.close();
const failed = results.filter((r) => !r.ok);
writeFileSync(join(here, "verify-result.json"), JSON.stringify({ passed: results.length - failed.length, total: results.length, results }, null, 1));
console.log(`${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);

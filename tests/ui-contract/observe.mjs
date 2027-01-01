import { readFile } from "node:fs/promises";
import { expect } from "@playwright/test";

export const density = JSON.parse(await readFile(new URL("../../spec/ui-density.json", import.meta.url), "utf8"));

export const COPY = {
  en: {
    screens: "Screens", library: "Library", upNext: "Up next", playlists: "Playlists",
    playback: "Playback controls", start: "Start", pause: "Pause", next: "Next track",
    language: "Language: English", languageJa: "Language: 日本語", languageId: "Language: Bahasa Indonesia",
    rescan: "Rescan", showLog: "Show log", retry: "Retry",
    detail: "Track details", edit: "Edit tags and year",
    tagEditor: (title) => `Edit tags: ${title}`,
    tagEntry: "Find or create a tag", saveOne: "Save 1 change",
    allowOff: "Play non-Funkot too: OFF",
    addingTo: "Adding to",
  },
  ja: {
    screens: "画面", library: "ライブラリ", upNext: "再生待ち", playlists: "プレイリスト",
    playback: "再生コントロール", start: "開始", pause: "一時停止", next: "次の曲",
    language: "言語: 日本語", languageJa: "言語: 日本語", languageId: "言語: Bahasa Indonesia",
    rescan: "再スキャン", showLog: "ログを表示", retry: "再試行",
    detail: "曲の詳細", edit: "タグと制作年を編集",
    tagEditor: (title) => `タグを編集: ${title}`,
    tagEntry: "タグを探す・新しく作る", saveOne: "1件の変更を保存",
    allowOff: "非Funkotも再生: OFF",
    addingTo: "追加先",
  },
  id: {
    screens: "Layar", library: "Pustaka", upNext: "Diputar berikutnya", playlists: "Playlist",
    playback: "Kontrol pemutaran", start: "Mulai", pause: "Jeda", next: "Lagu berikutnya",
    language: "Bahasa: Bahasa Indonesia", languageJa: "Bahasa: 日本語", languageId: "Bahasa: Bahasa Indonesia",
    rescan: "Pindai ulang", showLog: "Tampilkan log", retry: "Coba lagi",
    detail: "Detail lagu", edit: "Ubah tag dan tahun",
    tagEditor: (title) => `Sunting tag: ${title}`,
    tagEntry: "Cari atau buat tag", saveOne: "Simpan 1 perubahan",
    allowOff: "Putar non-Funkot juga: OFF",
    addingTo: "Tujuan",
  },
};

export function copyFor(locale) {
  return COPY[locale] ?? COPY.en;
}

export async function openFixture(page) {
  await page.goto("/tests/ui/");
  await expect(page.getByRole("tab", { name: COPY.en.library, exact: true })).toBeVisible({ timeout: 15000 });
  await expect(page.getByRole("toolbar", { name: COPY.en.playback })).toBeVisible();
}

export async function currentLocale(page) {
  return page.evaluate(() => document.documentElement.lang || "en");
}

export async function cycleLanguage(page) {
  const locale = await currentLocale(page);
  const copy = copyFor(locale);
  const menu = page.getByRole("button", { name: "menu", exact: true });
  if ((await menu.getAttribute("aria-expanded")) !== "true") await menu.click();
  await page.getByRole("button", { name: copy.language, exact: true }).click();
}

export async function setLocale(page, locale) {
  for (let i = 0; i < 4 && (await currentLocale(page)) !== locale; i += 1) {
    await cycleLanguage(page);
  }
  expect(await currentLocale(page)).toBe(locale);
  const menu = page.getByRole("button", { name: "menu", exact: true });
  if ((await menu.getAttribute("aria-expanded")) === "true") await page.keyboard.press("Escape");
}

export async function openTab(page, name) {
  const locale = await currentLocale(page);
  await page.getByRole("tablist", { name: copyFor(locale).screens }).getByRole("tab", { name, exact: true }).click();
}

export function libraryRows(count = 24) {
  const titles = ["Pulse", "Midnight on the coast — extended festival reconstruction with a very long title", "Dawn", "Afterglow", "帰り道のリミックス", "Last train"];
  const artists = ["DJ Example", "The extraordinarily long artist name featuring Another Imaginary Producer", "A", "Studio Example", "架空のアーティスト", "Guest"];
  return Array.from({ length: count }, (_, i) => ({
    path: `/fixture/music/dense-${i}.mp3`,
    content_hash: String(i).padStart(64, "0"),
    title: titles[i % titles.length],
    artist: artists[i % artists.length],
    duration_secs: 240 + (i % 6) * 17,
    analyzed: true, is_funkot: true, label: null,
    intro_bars: 32, outro_structure_bars: 32, outro_bars: 32,
    intro_manual: false, outro_manual: false, intro_low_confidence: false,
    outro_low_confidence: false, played_at_ms: null, added_order: count - i,
  }));
}

export async function loadDenseLibrary(page, count = 24) {
  const rows = libraryRows(count);
  await page.evaluate((rows) => {
    window.__uiFixture.setReply("refresh_library", { rows, scanId: 2, persistence_error: null });
  }, rows);
  const locale = await currentLocale(page);
  const copy = copyFor(locale);
  await page.getByRole("button", { name: "menu", exact: true }).click();
  await page.getByRole("button", { name: copy.rescan, exact: true }).click();
  await expect(page.getByRole("tab", { name: copy.library, exact: true })).toBeVisible();
  await expect(page.getByRole("listitem").filter({ hasText: rows[0].title }).first()).toBeVisible();
}

export async function openTrack(page, title = "Pulse") {
  const locale = await currentLocale(page);
  const detail = page.getByRole("complementary", { name: copyFor(locale).detail });
  if (await detail.isVisible()) return;
  const item = page.getByRole("listitem").filter({ hasText: title }).first();
  await item.getByRole("button").first().click();
  await expect(detail).toBeVisible();
}

export async function openTagEditor(page, title = "Pulse") {
  await openTrack(page, title);
  const locale = await currentLocale(page);
  const copy = copyFor(locale);
  await page.getByRole("button", { name: copy.edit, exact: true }).click();
  await expect(page.getByRole("complementary", { name: copy.tagEditor(title) })).toBeVisible();
}

export async function enlargeText(page, percent = density.text_enlargement.scale_percent) {
  await page.evaluate((percent) => {
    document.documentElement.style.fontSize = `${percent}%`;
    document.body.style.fontSize = "1rem";
  }, percent);
}

export async function reachable(locator) {
  return locator.evaluate((node) => {
    const box = node.getBoundingClientRect();
    if (!box.width || !box.height) return false;
    const x = Math.min(Math.max(box.left + box.width / 2, 1), innerWidth - 1);
    const y = Math.min(Math.max(box.top + box.height / 2, 1), innerHeight - 1);
    const top = document.elementFromPoint(x, y);
    return box.right <= document.documentElement.clientWidth + 1
      && !!top && (top === node || node.contains(top) || top.contains(node));
  });
}

export async function controlBoxes(page) {
  return page.evaluate(() => {
    const roles = "button, [role=button], [role=tab], [role=menuitem], [role=option], input:not([type=hidden]), select, textarea, summary";
    return [...document.querySelectorAll(roles)]
      .filter((el) => !el.disabled && el.getClientRects().length && getComputedStyle(el).visibility !== "hidden")
      .map((el) => {
        const box = el.getBoundingClientRect();
        return {
          name: el.getAttribute("aria-label") || el.textContent.trim().slice(0, 40),
          width: box.width,
          height: box.height,
        };
      })
      .filter((box) => box.width > 0 && box.height > 0);
  });
}

export async function fullyVisibleRows(page, list) {
  const playback = page.getByRole("toolbar", { name: copyFor(await currentLocale(page)).playback });
  const floor = (await playback.boundingBox())?.y ?? page.viewportSize().height;
  const items = list.getByRole("listitem");
  const count = await items.count();
  let visible = 0;
  for (let i = 0; i < count; i += 1) {
    const box = await items.nth(i).boundingBox();
    if (box && box.y >= 0 && box.y + box.height <= floor + 1) visible += 1;
  }
  return visible;
}

export async function clippedText(page, exceptions) {
  return page.evaluate((exceptions) => {
    const allowed = (el, text) => {
      if (el.closest("[aria-hidden=true]")) return true;
      const style = getComputedStyle(el);
      if (el.getBoundingClientRect().width <= 1 && (style.position === "absolute" || style.clip !== "auto")) return true;
      const row = el.closest("li");
      const button = el.closest("button");
      const title = button?.getAttribute("title") || "";
      const name = button?.getAttribute("aria-label") || "";
      const rowText = row?.textContent || "";
      return exceptions.some((exception) => {
        if (exception.text === "toolbar_destination") {
          return !!button && (title.includes(text) || name.includes(text) || (button.textContent || "").includes(text));
        }
        if (!row) return false;
        return ["track_title", "track_artist", "row_tag_summary"].includes(exception.text) && rowText.includes(text);
      });
    };
    const out = [];
    const vw = document.documentElement.clientWidth;
    const vh = window.innerHeight;
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const text = n.textContent.trim();
      const el = n.parentElement;
      if (!text || !el) continue;
      if (el.closest("details:not([open])") && !el.closest("summary")) continue;
      const cs = getComputedStyle(el);
      if (cs.visibility === "hidden" || !el.getClientRects().length || el.getBoundingClientRect().width <= 1) continue;
      if (allowed(el, text)) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      const rects = [...range.getClientRects()].filter((r) => r.width > 0.5 && r.height > 0.5);
      let why = "";
      for (const r of rects) {
        if (r.right > vw + 1 || r.left < -1) { why = "viewport"; break; }
        let scrollX = false;
        let scrollY = false;
        for (let a = el; a && a !== document.documentElement; a = a.parentElement) {
          const s = getComputedStyle(a);
          if (s.overflowX === "visible" && s.overflowY === "visible" && s.textOverflow !== "ellipsis") continue;
          const b = a.getBoundingClientRect();
          const left = b.left + a.clientLeft;
          const right = left + a.clientWidth;
          const top = b.top + a.clientTop;
          const bottom = top + a.clientHeight;
          if (!scrollX && s.overflowX !== "visible" && s.overflowX !== "auto" && s.overflowX !== "scroll" && (r.right > right + 1 || r.left < left - 1)) {
            why = "x";
            break;
          }
          if (!scrollY && (s.overflowY === "hidden" || s.overflowY === "clip") && (r.bottom > bottom + 1 || r.top < top - 1)) {
            why = "y";
            break;
          }
          scrollX ||= s.overflowX === "auto" || s.overflowX === "scroll";
          scrollY ||= s.overflowY === "auto" || s.overflowY === "scroll";
        }
        if (why) break;
        const scrollers = [];
        for (let a = el.parentElement; a; a = a.parentElement) {
          const oy = getComputedStyle(a).overflowY;
          if (oy === "auto" || oy === "scroll") scrollers.push(a);
        }
        const inView = scrollers.every((a) => {
          const b = a.getBoundingClientRect();
          return r.top >= b.top - 1 && r.bottom <= b.bottom + 1;
        }) && r.top >= 0 && r.bottom <= vh;
        if (!inView) continue;
        const hit = document.elementFromPoint(Math.min(vw - 1, r.left + r.width / 2), Math.min(vh - 1, r.top + r.height / 2));
        if (hit && hit !== el && !el.contains(hit) && !hit.contains(el) && getComputedStyle(hit).position !== "sticky" && getComputedStyle(hit.parentElement ?? hit).position !== "sticky") {
          why = "covered";
          break;
        }
      }
      if (why) out.push({ text: text.slice(0, 40), why });
    }
    return out;
  }, exceptions);
}

export async function unreachableControls(page) {
  const out = [];
  const controls = page.locator("button:enabled, input:enabled, select:enabled, textarea:enabled, [role=tab], [role=option]");
  const count = await controls.count();
  for (let i = 0; i < count; i += 1) {
    const control = controls.nth(i);
    if (!(await control.isVisible())) continue;
    await control.scrollIntoViewIfNeeded();
    if (!(await reachable(control))) {
      out.push(await control.evaluate((el) => el.getAttribute("aria-label") || el.textContent.trim().slice(0, 40)));
    }
  }
  return out;
}

// Text enlargement and clipping checks shared by verify.mjs and capture.mjs (#199 A).
//
// enlargeText(page, factor): stands in for the OS / WebView text size setting. Every px font-size
// in the page's own style sheets and the root size are multiplied; em and % follow from those, as
// they do under Android WebView textZoom. Layout boxes in px keep their size, so text that does not
// wrap shows up as clipped instead of the whole page simply zooming.
//
// clippedText(page): every visible text run whose glyphs fall outside a box that hides overflow
// (overflow hidden/clip, text-overflow, or the viewport). Text inside a vertically scrollable box
// counts as reachable when it is only beyond that box's top or bottom. Horizontal clipping and
// horizontal-only scrolling always count. `allow` names selectors that truncate by design because
// the full text is one action away (list rows open the detail; the condition line opens the sheet).

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// Local sheets loaded from file:// are opaque to cssRules in Chromium, so the sheet text is read here,
// scaled, and swapped in as an inline <style>. Throws when nothing was scaled: a check that enlarged
// no text proves nothing.
export async function enlargeText(page, factor = 2) {
  const hrefs = await page.evaluate(() => [...document.querySelectorAll('link[rel="stylesheet"]')].map((l) => l.href).filter((h) => h.startsWith("file:")));
  const sheets = hrefs.map((h) => {
    let n = 0;
    const css = readFileSync(fileURLToPath(h), "utf8").replace(/font-size:\s*([\d.]+)px/g, (_, v) => { n++; return `font-size: ${parseFloat(v) * factor}px`; });
    return { h, css, n };
  });
  const scaled = sheets.reduce((a, s) => a + s.n, 0);
  if (!scaled) throw new Error("enlargeText: no px font-size found to scale");
  await page.evaluate(({ sheets, f }) => {
    for (const { h, css } of sheets) {
      const link = [...document.querySelectorAll('link[rel="stylesheet"]')].find((l) => l.href === h);
      const st = document.createElement("style"); st.textContent = css; link.replaceWith(st);
    }
    document.documentElement.style.fontSize = `${16 * f}px`;
    window.__textZoom = f;
    window.dispatchEvent(new Event("resize"));
  }, { sheets, f: factor });
  await page.waitForTimeout(80);
  const body = await page.evaluate(() => parseFloat(getComputedStyle(document.body).fontSize));
  if (body < 15 * factor - 0.5) throw new Error(`enlargeText: body font-size ${body}px after scaling`);
  return scaled;
}

export const DESIGNED_TRUNCATION = [".r-title", ".r-sub", ".terms", ".now-text", ".demo"];

export async function clippedText(page, allow = DESIGNED_TRUNCATION) {
  return page.evaluate((allow) => {
    const SURFACES = ".sheet, .panel, .pop, .menu, .query, .selbar";
    const out = [];
    const vw = document.documentElement.clientWidth, vh = window.innerHeight;
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const text = n.textContent.trim();
      if (!text) continue;
      const el = n.parentElement;
      if (!el || el.closest("[hidden], .vh, script, style, select, option") || allow.some((s) => el.closest(s))) continue;
      const closed = el.closest("details:not([open])");
      if (closed && !el.closest("summary")) continue; // not rendered until opened
      const cs = getComputedStyle(el);
      if (cs.visibility === "hidden" || cs.display === "none" || !el.getClientRects().length) continue;
      const range = document.createRange(); range.selectNodeContents(n);
      const rects = [...range.getClientRects()].filter((r) => r.width > 0.5 && r.height > 0.5);
      if (!rects.length) continue;
      let why = "";
      for (const r of rects) {
        if (r.right > vw + 1 || r.left < -1) { why = "viewport"; break; }
        for (let a = el; a && a !== document.documentElement; a = a.parentElement) {
          const s = getComputedStyle(a);
          const ox = s.overflowX, oy = s.overflowY;
          if (ox === "visible" && oy === "visible" && s.textOverflow !== "ellipsis") continue;
          const b = a.getBoundingClientRect();
          const left = b.left + a.clientLeft, right = left + a.clientWidth;
          const top = b.top + a.clientTop, bottom = top + a.clientHeight;
          if (ox !== "visible" && (r.right > right + 1 || r.left < left - 1)) { why = `x in ${a.tagName.toLowerCase()}.${[...a.classList].join(".")}`; break; }
          if ((oy === "hidden" || oy === "clip") && (r.bottom > bottom + 1 || r.top < top - 1)) { why = `y in ${a.tagName.toLowerCase()}.${[...a.classList].join(".")}`; break; }
        }
        if (why) break;
        if (r.bottom < 0 || r.top > vh) { /* below the fold of the page: reachable by scrolling the page only if the page scrolls */
          const pageScrolls = document.scrollingElement.scrollHeight > vh + 1;
          let inScroller = false;
          for (let a = el.parentElement; a; a = a.parentElement) { const oy = getComputedStyle(a).overflowY; if ((oy === "auto" || oy === "scroll") && a.scrollHeight > a.clientHeight + 1) { inScroller = true; break; } }
          if (!pageScrolls && !inScroller) { why = "off-screen, not scrollable"; break; }
        }
      }
      if (!why) {
        // Text drawn under another part of the same surface (sheet, panel, pop-up) cannot be read.
        const surface = el.closest(SURFACES);
        // Only text that is in view right now: scrolled-away text is reachable by scrolling, and a sticky
        // head or foot passing over its own scroller's content is how sticky works.
        const scrollers = [];
        for (let a = el.parentElement; a; a = a.parentElement) { const oy = getComputedStyle(a).overflowY; if (oy === "auto" || oy === "scroll") scrollers.push(a); }
        const inView = (r) => scrollers.every((a) => { const b = a.getBoundingClientRect(); return r.top >= b.top + a.clientTop - 1 && r.bottom <= b.top + a.clientTop + a.clientHeight + 1; });
        const stickyIn = (h) => { for (let a = h; a; a = a.parentElement) { if (getComputedStyle(a).position === "sticky") return scrollers.includes(a.parentElement) || scrollers.some((sc) => sc.contains(a)); } return false; };
        for (const r of rects) {
          if (!surface || r.bottom < 0 || r.top > vh || r.right < 0 || r.left > vw || !inView(r)) continue;
          const hit = document.elementFromPoint(Math.min(vw - 1, r.left + r.width / 2), Math.min(vh - 1, r.top + r.height / 2));
          if (hit && hit !== el && !el.contains(hit) && !hit.contains(el) && hit.closest(SURFACES) === surface && !stickyIn(hit)) { why = `covered by ${hit.tagName.toLowerCase()}.${[...hit.classList].join(".")}`; break; }
        }
      }
      if (why) out.push({ text: text.slice(0, 40), where: `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`, why });
    }
    return out;
  }, allow);
}

// A control is usable when, after scrolling it into view, its centre hits the control itself
// (not something drawn over it) and the whole control lies inside the viewport horizontally.
// Scrolled the way keyboard focus scrolls (honouring scroll-padding), not by Playwright's helper.
export async function reachable(page, locator) {
  await locator.evaluate((e) => e.focus());
  await page.waitForTimeout(30);
  return locator.evaluate((e) => {
    const b = e.getBoundingClientRect();
    const vw = document.documentElement.clientWidth;
    const x = Math.min(Math.max(b.left + b.width / 2, 1), vw - 1), y = Math.min(Math.max(b.top + b.height / 2, 1), window.innerHeight - 1);
    const hit = document.elementFromPoint(x, y);
    return { inside: b.left >= -1 && b.right <= vw + 1 && b.width > 0, onTop: !!hit && (hit === e || e.contains(hit)), box: [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)] };
  });
}

/* One Entry Liner — #199 integrated candidate (search conditions, track detail, tag editing).
   One concept runs through all three areas:
   - one entry: a single field both finds and adds (search conditions; tags in the editor);
   - one line: confirmed conditions and pending changes are each a bounded sentence;
   - one panel: the right column (full screen when narrow) shows the dock, a track, or that
     track's editor, and always says how to get back to the same list and row.
   Prototype only: synthetic data, in-page save. Not product code. */
(() => {
  "use strict";
  const D = window.FKDATA, S = window.FKSERVICE, F = D.featured;
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  const nf = (n) => n.toLocaleString("ja-JP");
  const fold = S.fold;
  const norm = (s) => String(s).normalize("NFKC").trim();
  const low = (s) => norm(s).toLowerCase();
  const fmtDur = (s) => s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  const ICON = {
    x: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12l5.6 5.6-1.4 1.4-5.6-5.6L6.4 19 5 17.6 10.6 12 5 6.4z"/></svg>',
    plus: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z"/></svg>',
    back: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15.4 5 8.4 12l7 7-1.4 1.4L5.6 12l8.4-8.4z"/></svg>',
  };
  const isNarrow = () => window.innerWidth < 1100;
  const isPhone = () => window.innerWidth < 760;

  // ---------------------------------------------------------------- index
  // One pass over the library builds what search and counts need. Rebuilt after every save.
  const N = D.tracks.length;
  let keysByRow, unsetOk, rowText, countByKey, labelByKey, tagList, yearList, pendingNoYear;
  const sameName = new Map(), sameHash = new Map();
  for (const r of D.tracks) {
    const k = `${r.title}|${r.version}|${r.artist}`;
    if (!sameName.has(k)) sameName.set(k, []);
    sameName.get(k).push(r.id);
  }
  function rebuildHashGroups() {
    sameHash.clear();
    for (const r of D.tracks) if (r.content_hash) { if (!sameHash.has(r.content_hash)) sameHash.set(r.content_hash, []); sameHash.get(r.content_hash).push(r.id); }
  }
  const stateCache = new Map();
  const stateOfRow = (r) => { if (!r.content_hash) return null; if (!stateCache.has(r.content_hash)) stateCache.set(r.content_hash, S.stateOf(r.content_hash)); return stateCache.get(r.content_hash); };
  function rebuildIndex() {
    stateCache.clear(); rebuildHashGroups();
    keysByRow = new Array(N); unsetOk = new Uint8Array(N); rowText = new Array(N);
    countByKey = new Map(); labelByKey = new Map(); pendingNoYear = 0;
    for (let i = 0; i < N; i++) {
      const r = D.tracks[i], s = stateOfRow(r);
      const ks = new Set();
      if (s) for (const t of s.effective) {
        ks.add(t.key);
        const cur = labelByKey.get(t.key);
        if (cur === undefined || t.value < cur) labelByKey.set(t.key, t.value);
      }
      keysByRow[i] = ks;
      for (const k of ks) countByKey.set(k, (countByKey.get(k) || 0) + 1);
      const hasYear = s && s.effective.some((t) => t.kind === "year");
      if (s && !hasYear) {
        if (s.manual.year.mode === "unset" || s.metadata_status !== "pending") unsetOk[i] = 1; else pendingNoYear++;
      }
      rowText[i] = low(`${r.title} ${r.version} ${r.artist}`);
    }
    tagList = []; yearList = [];
    for (const [k, c] of countByKey) {
      const e = { key: k, label: labelByKey.get(k), count: c, l: low(labelByKey.get(k)) };
      (k.startsWith("year:") ? yearList : tagList).push(e);
    }
    tagList.sort((a, b) => b.count - a.count);
  }

  // ---------------------------------------------------------------- filter (#199 decision 2026-12-13)
  // TagFilter { keys, mode: all|any, yearUnset } AND text.
  // A track has at most one year, so the selected years always join with OR:
  //   all: (year A or year B) and every tag;  any: any year or any tag.
  // Text and yearUnset are always an extra AND. Paused conditions are left out before this runs.
  const isYear = (k) => k.startsWith("year:");
  function matcher(f) {
    const years = f.keys.filter(isYear), tags = f.keys.filter((k) => !isYear(k));
    const t = f.text ? low(f.text) : "";
    return (i) => {
      if (t && !rowText[i].includes(t)) return false;
      const ks = keysByRow[i];
      if (f.keys.length) {
        const yearHit = years.some((k) => ks.has(k));
        if (f.mode === "all") {
          if (years.length && !yearHit) return false;
          if (!tags.every((k) => ks.has(k))) return false;
        } else if (!yearHit && !tags.some((k) => ks.has(k))) return false;
      }
      if (f.yearUnset && !unsetOk[i]) return false;
      return true;
    };
  }
  function count(f) { const m = matcher(f); let n = 0; for (let i = 0; i < N; i++) if (m(i)) n++; return n; }
  // The active filter: every condition the user has not paused. `over` replaces fields after pausing.
  const filterOf = (over = {}) => ({
    text: st.paused.has("text") ? "" : st.text,
    keys: st.keys.filter((k) => !st.paused.has(k)),
    mode: st.mode,
    yearUnset: st.yearUnset && !st.paused.has("unset"),
    ...over,
  });
  // The filter with one more condition paused (or resumed), for "止めると N曲".
  const filterToggling = (k) => {
    const p = new Set(st.paused); p.has(k) ? p.delete(k) : p.add(k);
    return { text: p.has("text") ? "" : st.text, keys: st.keys.filter((x) => !p.has(x)), mode: st.mode, yearUnset: st.yearUnset && !p.has("unset") };
  };
  const hasConditions = () => st.keys.length > 0 || !!st.text || st.yearUnset;
  const hasActive = () => { const f = filterOf(); return f.keys.length > 0 || !!f.text || f.yearUnset; };

  // ---------------------------------------------------------------- state
  const st = {
    q: "", sug: [], sugActive: 0, sugHint: "",
    text: "", keys: [], mode: "all", yearUnset: false, paused: new Set(),
    sheet: false, sheetFocus: null,
    fb: null,              // null | {at:"query"|"row"|"detail"|"sel"|"editor", id?, msg, undo?} — result shown where the user acted
    sideW: 384,            // desktop detail width for this session
    panel: null,           // null | {kind:"detail", id, tagsOpen, tagQ} | {kind:"edit", ses}
    sel: null,             // null | Set of row ids
    shown: 60, kept: new Set(), lastRowId: null,
    dock: { manual: 4, auto: 3 },
  };
  let results = [];

  function computeResults() {
    const m = matcher(filterOf());
    results = [];
    for (let i = 0; i < N; i++) if (m(i) || st.kept.has(i)) results.push(i);
  }

  // ---------------------------------------------------------------- labels
  const kindWord = (k) => (k === "text" ? "文字" : isYear(k) ? "制作年" : "タグ");
  const termLabel = (k) => (isYear(k) ? `${k.slice(5)}年` : `「${labelByKey.get(k) ?? k.slice(4)}」`);
  const plainLabel = (k) => (isYear(k) ? `${k.slice(5)}年` : labelByKey.get(k) ?? k.slice(4));
  const joinWord = () => (st.mode === "all" ? "かつ" : "または");
  function sentence() {
    // Describes only the active (not paused) conditions.
    // "2015年か2016年で、「日本人トラックメーカー」と「アニソンremix」が付いた曲"
    const f = filterOf();
    const years = f.keys.filter(isYear).map(termLabel), tags = f.keys.filter((k) => !isYear(k)).map(termLabel);
    const parts = [];
    if (f.mode === "all") {
      if (years.length) parts.push(`${years.join("か")}${years.length > 1 ? "のどれか" : ""}`);
      if (tags.length) parts.push(`${tags.join("と")}${tags.length > 2 ? "のすべて" : tags.length > 1 ? "の両方" : ""}が付いた`);
    } else if (f.keys.length) {
      parts.push(`${[...years, ...tags].join("か")}${f.keys.length > 1 ? "のどれか1つに当てはまる" : ""}`);
    }
    if (f.text) parts.push(`曲名かアーティストに「${f.text}」を含む`);
    if (f.yearUnset) parts.push("制作年がない");
    if (!parts.length) return "すべての曲（条件はすべて止めています）";
    return parts.join("、") + "曲";
  }

  // ---------------------------------------------------------------- suggestions (search)
  function editDistance(a, b) {
    if (Math.abs(a.length - b.length) > 2) return 9;
    const d = Array.from({ length: a.length + 1 }, (_, i) => [i]);
    for (let j = 1; j <= b.length; j++) d[0][j] = j;
    for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++) d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    return d[a.length][b.length];
  }
  function buildSuggestions(raw) {
    const q = norm(raw), ql = q.toLowerCase();
    if (!q) return { items: [], hint: "" };
    const out = [];
    const after = (over) => (hasActive() ? count(filterOf(over)) : null);
    const plus = (key) => ({ keys: [...filterOf().keys, key] });
    const inUse = (key) => (st.keys.includes(key) ? (st.paused.has(key) ? "条件にあります（止めています）" : "条件にあります") : "");
    // years: only for digits
    let years = [];
    if (/^\d{1,4}$/.test(q)) years = yearList.filter((y) => y.label.startsWith(q)).sort((a, b) => (b.label === q) - (a.label === q) || b.count - a.count).slice(0, q.length === 4 ? 1 : 3);
    const tags = tagList.filter((t) => t.l.includes(ql))
      .map((t) => ({ t, r: t.l === ql ? 0 : t.l.startsWith(ql) ? 1 : 2 }))
      .sort((a, b) => a.r - b.r || b.t.count - a.t.count).slice(0, 6).map((x) => x);
    const strong = years.some((y) => y.label === q) || tags.some((x) => x.r < 2);
    const textN = count({ text: q, keys: [], mode: "all", yearUnset: false });
    const textItem = { kind: "text", value: q, total: textN, after: after({ text: q }), disabled: textN === 0 ? "一致する曲名・アーティストはありません" : st.text === q ? (st.paused.has("text") ? "条件にあります（止めています）" : "条件にあります") : "" };
    if (!strong) out.push(textItem);
    for (const y of years) out.push({ kind: "year", key: y.key, label: y.label, total: y.count, after: st.keys.includes(y.key) ? null : after(plus(y.key)), disabled: inUse(y.key) });
    const fl = (v) => v.replace(/[\sー・-]/g, "");
    const near = (a, b) => a.key !== b.key && editDistance(fl(a.l), fl(b.l)) <= 2;
    for (const [i, { t }] of tags.entries()) out.push({ kind: "tag", key: t.key, label: t.label, total: t.count, similar: i > 0 && near(tags[0].t, t) ? tags[0].t.label : undefined, after: st.keys.includes(t.key) ? null : after(plus(t.key)), disabled: inUse(t.key) });
    // similar names that are different tags (not ASCII-case variants: those are one tag already)
    const top = tags[0]?.t;
    if (top && q.length >= 3) {
      const base = top.l.replace(/[\sー・-]/g, "");
      const shown = new Set(tags.map((x) => x.t.key));
      const sim = tagList.filter((t) => !shown.has(t.key) && t.l[0] === top.l[0] && editDistance(base, t.l.replace(/[\sー・-]/g, "")) <= 2).slice(0, 2);
      for (const t of sim) out.push({ kind: "tag", key: t.key, label: t.label, total: t.count, similar: top.label, after: st.keys.includes(t.key) ? null : after(plus(t.key)), disabled: inUse(t.key) });
    }
    if (strong) out.push(textItem);
    let hint = "";
    const y = out.find((i) => i.kind === "year"), tg = out.find((i) => i.kind === "tag" && y && fold(i.label) === fold(y.label));
    if (y && tg) hint = `「${q}」は制作年にもタグにもあります。別の条件です。`;
    const first = out.findIndex((i) => !i.disabled);
    return { items: out, hint, active: first < 0 ? 0 : first };
  }
  function renderSuggest() {
    const box = $("suggest"), input = $("q");
    if (!st.sug.length) { box.hidden = true; input.setAttribute("aria-expanded", "false"); input.removeAttribute("aria-activedescendant"); return; }
    const showAfter = hasActive();
    let h = st.sugHint ? `<p class="sg-hint">${esc(st.sugHint)}</p>` : "";
    if (showAfter) h += `<p class="sg-cols" aria-hidden="true"><span>ライブラリ全体</span><span>足すと</span></p>`;
    h += st.sug.map((it, i) => {
      const val = it.kind === "text" ? `<span class="q">「</span>${esc(it.value)}<span class="q">」を含む曲名・アーティスト</span>` : it.kind === "year" ? `${esc(it.label)}年` : esc(it.label);
      const sub = it.similar ? `<span class="sg-sub">似た名前（「${esc(it.similar)}」とは別のタグ）</span>` : it.disabled ? `<span class="sg-sub">${esc(it.disabled)}</span>` : "";
      const nums = it.disabled.startsWith("条件にあります") ? "" : `<span class="sg-n">${nf(it.total)}曲</span>${showAfter ? `<span class="sg-n sg-after">${it.after === null ? "" : `<b>${nf(it.after)}</b>曲`}</span>` : ""}`;
      const name = `${kindWord(it.kind === "text" ? "text" : it.key)} ${it.kind === "text" ? `「${it.value}」を含む` : it.kind === "year" ? `${it.label}年` : it.label}${it.disabled ? `、${it.disabled}` : `、ライブラリ全体で${nf(it.total)}曲${showAfter && it.after !== null ? `、足すと${nf(it.after)}曲` : ""}`}${it.similar ? "、似た名前の別のタグ" : ""}`;
      return `<div class="sg${i === st.sugActive ? " is-active" : ""}${showAfter ? " has-after" : ""}${it.kind === "text" && i > 0 ? " sg-text" : ""}" role="option" id="sg${i}" data-i="${i}" data-kind="${it.kind}" aria-selected="${i === st.sugActive}" aria-label="${esc(name)}"${it.disabled ? ' aria-disabled="true"' : ""}>
        <span class="sg-kind">${kindWord(it.kind === "text" ? "text" : it.key)}</span><span class="sg-val">${val}${sub}</span>${nums}</div>`;
    }).join("");
    box.innerHTML = h; box.hidden = false;
    input.setAttribute("aria-expanded", "true");
    input.setAttribute("aria-activedescendant", `sg${st.sugActive}`);
    const a = box.querySelector(".is-active"); if (a) a.scrollIntoView({ block: "nearest" });
  }
  function onInput() {
    st.q = $("q").value;
    const r = buildSuggestions(st.q);
    st.sug = r.items; st.sugHint = r.hint; st.sugActive = r.active ?? 0;
    renderSuggest();
  }
  function choose(i) {
    const it = st.sug[i];
    if (!it || it.disabled) return;
    const before = snapshotQuery();
    if (it.kind === "text") { st.text = it.value; st.paused.delete("text"); }
    else st.keys = [...st.keys, it.key];
    $("q").value = ""; st.q = ""; st.sug = []; renderSuggest();
    st.shown = 60; st.kept.clear();
    render();
    feedback({ at: "query", msg: `${it.kind === "text" ? `文字「${it.value}」` : `${kindWord(it.key)} ${it.kind === "year" ? `${it.label}年` : it.label}`}を条件に足しました。${nf(results.length)}曲。`, undo: before });
    $("q").focus();
  }

  // ---------------------------------------------------------------- condition line
  // Conditions keep the order they were added in; pausing never moves one.
  function terms() {
    const list = [];
    const years = st.keys.filter(isYear), tags = st.keys.filter((k) => !isYear(k));
    for (const k of [...years, ...tags]) list.push({ k, label: termLabel(k) });
    if (st.text) list.push({ k: "text", label: `「${st.text}」を含む`, kind: "text" });
    if (st.yearUnset) list.push({ k: "unset", label: "制作年なし" });
    return list.map((t) => ({ ...t, paused: st.paused.has(t.k) }));
  }
  function joinBetween(a, b) {
    if (b.k === "unset" || b.k === "text" || a.k === "text" || a.k === "unset") return "かつ";
    if (isYear(a.k) && isYear(b.k)) return "または";
    return joinWord();
  }
  function renderLine() {
    const el = $("line");
    const all = terms();
    if (!all.length) { el.hidden = true; el.innerHTML = ""; return; }
    el.hidden = false;
    // The everyday line shows the active conditions; paused ones are counted, and listed in the sheet.
    const list = all.filter((t) => !t.paused);
    const nPaused = all.length - list.length;
    const n = all.length;
    const phone = isPhone();
    const termHtml = list.map((t, i) => `${i ? `<span class="t-join" aria-hidden="true">${joinBetween(list[i - 1], t)}</span>` : ""}<span class="term" data-k="${esc(t.k)}" data-i="${i}">${phone
      ? `<span class="t-label">${esc(t.label)}</span>`
      : `<button type="button" class="t-btn" data-act="term" data-k="${esc(t.k)}" aria-label="条件 ${esc(t.label)} を条件の一覧で見る"><span class="t-label">${esc(t.label)}</span></button><button type="button" class="t-x" data-act="drop" data-k="${esc(t.k)}" aria-label="${esc(t.label)} を外す">${ICON.x}</button>`}</span>`).join("")
      + (list.length ? "" : `<span class="t-none">条件はすべて止めています</span>`);
    const pausedWord = nPaused ? `・止めている${nPaused}` : "";
    el.innerHTML = `${phone ? `<button type="button" class="terms terms-btn" data-act="sheet" aria-expanded="${st.sheet}" aria-controls="sheet" aria-label="条件 ${n}件${nPaused ? `（${nPaused}件は止めています）` : ""}：${esc(sentence())}。条件の一覧を開く">` : `<div class="terms" role="group" aria-label="条件 ${n}件">`}${termHtml}<span class="t-more" hidden></span>${phone && nPaused ? `<span class="t-paused">${pausedWord.slice(1)}</span>` : ""}${phone ? "</button>" : "</div>"}
      ${phone ? "" : `<button type="button" class="t-logic${st.mode === "any" || st.yearUnset || nPaused ? " is-marked" : ""}" data-act="sheet" aria-expanded="${st.sheet}" aria-controls="sheet">条件 ${n}${st.mode === "any" && st.keys.length > 1 ? "・どれか" : ""}${pausedWord}</button>`}
      <button type="button" class="icon-btn t-clear" data-act="clear" aria-label="条件をすべて外す">${ICON.x}</button>`;
    fitLine();
  }
  function fitLine() {
    // Keep the line to one row: hide trailing terms and say "ほか N件".
    const box = $("line").querySelector(".terms"); if (!box) return;
    const items = [...box.querySelectorAll(".term")];
    const joins = [...box.querySelectorAll(".t-join")];
    const more = box.querySelector(".t-more");
    items.forEach((x) => (x.hidden = false)); joins.forEach((x) => (x.hidden = false)); more.hidden = true;
    let hidden = 0;
    while (box.scrollWidth > box.clientWidth + 1 && hidden < items.length - 1) {
      hidden++;
      const idx = items.length - hidden;
      items[idx].hidden = true; if (joins[idx - 1]) joins[idx - 1].hidden = true;
      more.hidden = false; more.textContent = `ほか ${hidden}件`;
    }
    if (hidden && box.scrollWidth > box.clientWidth + 1) items[0].classList.add("is-squeezed");
  }
  const snapshotQuery = () => ({ keys: [...st.keys], text: st.text, yearUnset: st.yearUnset, mode: st.mode, paused: new Set(st.paused) });
  function restoreQuery(snap, what) {
    Object.assign(st, { ...snap, paused: new Set(snap.paused) }); st.kept.clear(); render();
    feedback({ at: st.sheet ? "sheet" : "query", msg: `${what}を元に戻しました。${nf(results.length)}曲。` });
  }
  function labelOfTerm(k) { return k === "text" ? `「${st.text}」を含む` : k === "unset" ? "制作年なし" : termLabel(k); }
  function dropKey(k) {
    const before = snapshotQuery();
    const label = labelOfTerm(k);
    if (k === "text") st.text = "";
    else if (k === "unset") st.yearUnset = false;
    else st.keys = st.keys.filter((x) => x !== k);
    st.paused.delete(k);
    st.kept.clear(); st.shown = 60;
    render();
    feedback({ at: st.sheet ? "sheet" : "query", msg: `${label} を外しました。${nf(results.length)}曲。`, undo: before });
  }
  function togglePause(k) {
    const label = labelOfTerm(k);
    const was = st.paused.has(k);
    was ? st.paused.delete(k) : st.paused.add(k);
    st.kept.clear(); st.shown = 60;
    render();
    feedback({ at: st.sheet ? "sheet" : "query", msg: `${label} を${was ? "再開しました" : "止めました（外してはいません）"}。${nf(results.length)}曲。` });
  }
  function clearAll() {
    const before = snapshotQuery();
    st.keys = []; st.text = ""; st.yearUnset = false; st.paused = new Set(); st.sheet = false; st.kept.clear();
    render();
    feedback({ at: "query", msg: `条件をすべて外しました。${nf(results.length)}曲。`, undo: before });
  }

  // ---------------------------------------------------------------- feedback near the action
  // One result at a time, drawn next to the control that caused it. The visible text is not a live
  // region (it is re-rendered); the same sentence is announced once through #live.
  function feedback(fb) {
    st.fb = fb;
    render();
    announce(fb.msg);
  }
  function fbHtml(at, id) {
    const fb = st.fb;
    if (!fb || fb.at !== at || (id !== undefined && fb.id !== id)) return "";
    return `<p class="fb${fb.bad ? " is-bad" : ""}" data-fb="${at}"><span class="fb-msg">${esc(fb.msg)}</span>${fb.undo ? `<button type="button" class="link" data-act="fbUndo">元に戻す</button>` : ""}${fb.retry ? `<button type="button" class="link" data-act="${fb.retry}">${esc(fb.retryLabel || "もう一度")}</button>` : ""}<button type="button" class="icon-btn fb-x" data-act="fbClose" aria-label="このお知らせを閉じる">${ICON.x}</button></p>`;
  }

  // ---------------------------------------------------------------- notice (0 results, contradictions, pending)
  function renderNotice() {
    const el = $("notice");
    const parts = [];
    const f = filterOf();
    const years = f.keys.filter(isYear);
    if (!results.length && hasActive()) {
      const acts = [];
      let why = "この条件に当てはまる曲はありません。";
      const pauseAct = (k, label) => ({ label: `${label} を止める`, n: count(filterToggling(k)), act: "pause", k });
      if (f.yearUnset && years.length && (f.mode === "all" || !f.keys.some((k) => !isYear(k)))) {
        // "制作年なし" is always an extra AND, so it cannot meet a year condition.
        why = `「制作年なし」は${years.map(termLabel).join("・")}と同時には満たせません（制作年なしは、つなぎ方にかかわらず「かつ」で効きます）。`;
        acts.push(pauseAct("unset", "制作年なし"));
        if (years.length === 1) acts.push(pauseAct(years[0], termLabel(years[0])));
        else acts.push({ label: `制作年 ${years.length}件をまとめて止める`, n: count({ ...f, keys: f.keys.filter((k) => !isYear(k)) }), act: "pauseYears" });
      } else {
        const cands = terms().filter((t) => !t.paused).map((t) => pauseAct(t.k, t.label)).filter((c) => c.n > 0).sort((a, b) => b.n - a.n).slice(0, 2);
        acts.push(...cands);
        if (f.mode === "all" && f.keys.length > 1) { const n = count({ ...f, mode: "any" }); if (n) acts.push({ label: "つなぎ方を「どれか1つ」にする", n, act: "modeAny" }); }
      }
      if (!acts.length) why += "条件を外すか、別の言葉で探してください。";
      parts.push(`<div class="n-warn" role="status"><p>${esc(why)}</p>${acts.length ? `<p class="n-how">止めた条件は条件の一覧から再開できます。</p>` : ""}<div class="n-acts">${acts.map((a) => `<button type="button" data-act="${a.act}"${a.k ? ` data-k="${esc(a.k)}"` : ""}>${esc(a.label)}<span>${nf(a.n)}曲</span></button>`).join("")}</div></div>`);
    }
    if (f.yearUnset && pendingNoYear) parts.push(`<p class="n-info">制作年を読み込み中の${nf(pendingNoYear)}曲は含めていません（読み込みが終わると、年がなければ加わります）。</p>`);
    const q = fbHtml("query");
    if (q) parts.unshift(q);
    el.hidden = !parts.length; el.innerHTML = parts.join("");
  }

  // ---------------------------------------------------------------- conditions sheet (the advanced surface)
  function renderSheet() {
    const el = $("sheet");
    if (!st.sheet) { el.hidden = true; el.innerHTML = ""; return; }
    const list = terms();
    const f = filterOf();
    const total = results.length - [...st.kept].filter((i) => !matcher(f)(i)).length;
    const nAll = count({ ...f, mode: "all" }), nAny = count({ ...f, mode: "any" });
    const nUnset = count({ ...f, yearUnset: !f.yearUnset });
    const nPaused = list.filter((t) => t.paused).length;
    const activeN = list.length - nPaused;
    const activeKeys = f.keys.length;
    el.innerHTML = `
      <div class="sheet-head">
        <h2 id="sheetTitle">条件 ${list.length}件${nPaused ? `<small>（止めている ${nPaused}件）</small>` : ""}</h2>
        <span class="sheet-n" aria-label="${nf(total)}曲">${nf(total)}<small>曲</small></span>
        <button type="button" class="icon-btn" data-act="sheetClose" aria-label="条件の一覧を閉じる">${ICON.x}</button>
      </div>
      <p class="sheet-sentence">${esc(activeN <= 4 ? sentence() : `${activeN}件の条件${activeKeys > 1 ? (st.mode === "all" ? "（制作年はどれか1つ）すべてに" : "のどれか1つに") : "に"}当てはまる曲${f.yearUnset && activeKeys ? "（制作年なしは常に「かつ」）" : ""}`)}</p>
      ${fbHtml("sheet")}
      <ul class="c-list" aria-label="条件">${list.map((t) => {
        const n = count(filterToggling(t.k));
        const nDrop = t.paused ? null : count(t.k === "text" ? { ...f, text: "" } : t.k === "unset" ? { ...f, yearUnset: false } : { ...f, keys: f.keys.filter((x) => x !== t.k) });
        const val = t.k === "unset" ? "なし" : t.label.replace(/^「|」$/g, "");
        return `<li class="c-row${st.sheetFocus === t.k ? " is-focus" : ""}${t.paused ? " is-paused" : ""}" data-k="${esc(t.k)}">
          <span class="c-kind">${t.k === "unset" ? "制作年" : kindWord(t.k)}</span>
          <span class="c-val">${esc(val)}${t.paused ? `<span class="c-state">止めています</span>` : ""}</span>
          <span class="c-n">${t.paused ? `再開すると ${nf(n)}曲` : `止めると ${nf(n)}曲`}</span>
          <span class="c-acts"><button type="button" class="btn-line c-pause" data-act="pause" data-k="${esc(t.k)}" aria-pressed="${t.paused}" aria-label="${esc(t.label)} を${t.paused ? `再開する（再開すると${nf(n)}曲）` : `止める（止めると${nf(n)}曲）`}">${t.paused ? "再開" : "止める"}</button><button type="button" class="icon-btn" data-act="drop" data-k="${esc(t.k)}" aria-label="${esc(t.label)} を外す${nDrop === null ? "" : `（外すと${nf(nDrop)}曲）`}">${ICON.x}</button></span></li>`;
      }).join("")}</ul>
      ${st.keys.length > 1 ? `<fieldset class="logic"><legend>つなぎ方</legend>
        <label><input type="radio" name="mode" value="all"${st.mode === "all" ? " checked" : ""}> すべて満たす <span>${nf(nAll)}曲・制作年どうしは「どれか」</span></label>
        <label><input type="radio" name="mode" value="any"${st.mode === "any" ? " checked" : ""}> どれか1つ <span>${nf(nAny)}曲</span></label></fieldset>` : ""}
      <label class="unset-opt"><input type="checkbox" data-act="unset"${st.yearUnset ? " checked" : ""}> さらに制作年がない曲に絞る <span>${nf(nUnset)}曲・つなぎ方にかかわらず「かつ」</span></label>
      <div class="sheet-foot">
        <button type="button" class="btn-quiet" data-act="clear">すべて外す</button>
        <span class="grow"></span>
        <button type="button" class="btn" data-act="sheetDone">${nf(total)}曲を見る</button>
      </div>`;
    el.hidden = false;
    padSheet();
  }
  // Keep focused rows clear of the sticky head and foot when the sheet scrolls to them.
  function padSheet() {
    const el = $("sheet"); if (el.hidden) return;
    el.style.scrollPaddingTop = `${el.querySelector(".sheet-head").offsetHeight + 4}px`;
    el.style.scrollPaddingBottom = `${el.querySelector(".sheet-foot").offsetHeight + 4}px`;
  }
  function openSheet(focusKey) {
    st.sheet = true; st.sheetFocus = focusKey || null; render();
    const target = focusKey ? $("sheet").querySelector(`.c-row[data-k="${CSS.escape(focusKey)}"] button`) : $("sheet").querySelector("h2");
    if (target) { if (!focusKey) target.setAttribute("tabindex", "-1"); target.focus(); }
  }
  function closeSheet(toList) {
    st.sheet = false; st.sheetFocus = null; if (st.fb?.at === "sheet") st.fb = null; render();
    if (toList) { const f = $("rows").querySelector(".row-main"); (f || $("q")).focus(); }
    else { const b = $("line").querySelector("[data-act=sheet]"); (b || $("q")).focus(); }
  }

  // ---------------------------------------------------------------- results
  function rowBadges(r) {
    const out = [];
    const group = otherNamesakes(r);
    if (group.length) out.push(`<span class="badge b-name">${r.fmt.toUpperCase()}・同名${group.length + 1}件</span>`);
    const s = stateOfRow(r);
    const copies = r.content_hash ? (sameHash.get(r.content_hash) || []).length : 0;
    if (copies > 1) out.push(`<span class="badge b-copy">同じ内容 ${copies}件</span>`);
    if (!r.content_hash) out.push(`<span class="badge b-wait">識別待ち</span>`);
    if (s && s.metadata_status === "pending") out.push(`<span class="badge b-wait">読み込み中</span>`);
    if (st.kept.has(r.id) && !matcher(filterOf())(r.id)) out.push(`<span class="badge b-out">今の条件から外れました</span>`);
    return out.join("");
  }
  // same title/version/artist but different content: a different file with its own tags
  const otherNamesakes = (r) => sameName.get(`${r.title}|${r.version}|${r.artist}`).filter((i) => i !== r.id && (!r.content_hash || D.tracks[i].content_hash !== r.content_hash));
  const yearCell = (r) => { const s = stateOfRow(r); if (!s) return "—"; if (s.metadata_status === "pending") return "…"; const y = s.effective.find((t) => t.kind === "year"); return y ? y.value : "—"; };
  const titleOf = (r) => r.title || r.path.split("/").pop();
  function renderResults() {
    const bar = $("resultsBar");
    const shownCount = results.length;
    const f = filterOf();
    const yearsN = f.keys.filter(isYear).length;
    const nPaused = st.paused.size;
    const desc = (!hasActive() ? "すべての曲" : f.keys.length > 1 ? (f.mode === "all" ? (yearsN > 1 ? "制作年はどれか1つ、ほかはすべてに一致" : "条件すべてに一致") : "条件のどれか1つに一致") : "条件に一致") + (nPaused ? `・${nPaused}件は止めています` : "");
    bar.innerHTML = `<span class="count" aria-hidden="true">${nf(shownCount)}</span><span class="count-sub"><span class="vh">${nf(shownCount)}</span>曲 <span class="soft">${esc(desc)}${f.yearUnset ? "・制作年なし" : ""}</span></span><span class="grow"></span>
      <span class="sort soft">新しく追加した順</span>
      <button type="button" class="btn-quiet" data-act="${st.sel ? "selEnd" : "selStart"}" aria-pressed="${!!st.sel}">${st.sel ? "選ぶのをやめる" : "まとめて選ぶ"}</button>`;
    renderSelbar();
    const ol = $("rows");
    const slice = results.slice(0, st.shown);
    const openId = st.panel ? (st.panel.kind === "detail" ? st.panel.id : st.panel.ses.originId) : null;
    ol.innerHTML = slice.map((i) => {
      const r = D.tracks[i];
      const sel = st.sel && st.sel.has(i);
      const t = titleOf(r);
      const bare = !r.title || !r.artist;
      return `<li class="row${openId === i ? " is-open" : ""}${sel ? " is-sel" : ""}" data-id="${i}">
        ${st.sel ? `<input type="checkbox" class="row-check" data-act="selRow" data-id="${i}" aria-label="${esc(t)} を選ぶ"${sel ? " checked" : ""}>` : ""}
        <button type="button" class="row-main" data-act="${st.sel ? "selRowMain" : "open"}" data-id="${i}" aria-label="${esc(`${t}${r.version ? ` (${r.version})` : ""}、${r.artist || "アーティスト不明"}、${r.fmt.toUpperCase()}`)}${st.sel ? "" : "、詳細を開く"}"${openId === i ? ' aria-current="true"' : ""}>
          <span class="r-title${bare ? " is-bare" : ""}">${esc(t)}${r.version ? ` <span class="r-ver">(${esc(r.version)})</span>` : ""}</span>
          <span class="r-sub"><span class="r-artist${r.artist ? "" : " is-bare"}">${esc(r.artist || "アーティスト不明")}</span>${rowBadges(r)}</span>
        </button>
        <span class="r-year" aria-label="制作年 ${esc(yearCell(r))}">${esc(yearCell(r))}</span>
        <span class="r-dur">${fmtDur(r.dur)}</span>
        <button type="button" class="icon-btn r-add" data-act="addQueue" data-id="${i}" data-from="row" aria-label="${esc(t)} を再生待ちに追加">${ICON.plus}</button>
        ${fbHtml("row", i)}
      </li>`;
    }).join("");
    $("empty").hidden = results.length > 0;
    $("empty").textContent = results.length ? "" : "当てはまる曲はありません。";
    $("more").innerHTML = results.length > st.shown ? `<button type="button" class="btn-quiet" data-act="more">さらに表示（残り ${nf(results.length - st.shown)}曲）</button>` : "";
  }
  function renderSelbar() {
    const el = $("selbar");
    if (!st.sel) { el.hidden = true; return; }
    const ids = [...st.sel];
    const visible = new Set(results);
    const shownSel = ids.filter((i) => visible.has(i));
    const hidden = ids.length - shownSel.length;
    const editable = shownSel.filter((i) => D.tracks[i].content_hash);
    const noId = shownSel.length - editable.length;
    const notes = [];
    if (hidden) notes.push(`検索外の選択 ${hidden}曲はタグ編集に含めません`);
    if (noId) notes.push(`識別待ち ${noId}曲は編集できません`);
    el.hidden = false;
    el.innerHTML = `<span class="sel-n"><b>${ids.length}</b>曲を選択中</span>
      <button type="button" class="btn-quiet" data-act="selQueue"${ids.length ? "" : " disabled"}>再生待ちに追加</button>
      <button type="button" class="btn" data-act="batch"${editable.length ? "" : " disabled"}>タグと年を編集（${editable.length}曲）</button>
      ${notes.length ? `<span class="sel-note">${esc(notes.join("・"))}</span>` : ""}
      ${fbHtml("sel")}`;
  }

  // ---------------------------------------------------------------- side: dock / detail / editor
  function destStrip() {
    return `<p class="dest"><span class="soft">追加先</span> <b>再生待ち</b> <span class="soft">${st.dock.manual + st.dock.auto}曲</span>${isNarrow() ? "" : ` <button type="button" class="link" data-act="showDock">追加先を表示</button>`}</p>`;
  }
  // Desktop detail width: 384px by default, widened by drag or keyboard for this session only.
  const SIDE_MIN = 320, SIDE_DEFAULT = 384, LIST_MIN = 640;
  const sideMax = () => Math.max(SIDE_MIN, window.innerWidth - LIST_MIN);
  const clampSide = (w) => Math.round(Math.min(sideMax(), Math.max(SIDE_MIN, w)));
  function renderSplit() {
    const sp = $("split");
    const on = !!st.panel && !isNarrow();
    sp.hidden = !on;
    document.body.style.setProperty("--panel-w", `${clampSide(st.sideW)}px`);
    if (!on) return;
    const w = clampSide(st.sideW);
    sp.setAttribute("aria-valuemin", SIDE_MIN); sp.setAttribute("aria-valuemax", sideMax()); sp.setAttribute("aria-valuenow", w);
    sp.setAttribute("aria-valuetext", `詳細の幅 ${w}ピクセル、一覧 ${window.innerWidth - w}ピクセル`);
    sp.title = "ドラッグか ← → キーで幅を変える（ダブルクリックで元の幅）";
  }
  function setSide(w) { st.sideW = clampSide(w); renderSplit(); fitLine(); }
  function renderSide() {
    const el = $("side");
    document.body.classList.toggle("panel-open", !!st.panel);
    renderSplit();
    if (!st.panel) {
      el.removeAttribute("aria-labelledby");
      el.innerHTML = `<div class="dock"><p class="dock-k"><b>追加先</b> 曲の ＋ でここに入ります</p><h2 class="dock-name">再生待ち</h2><p class="soft dock-n">手で選んだ曲 ${st.dock.manual}・自動選曲 ${st.dock.auto}</p><p class="soft dock-note">（追加先ドックは #199 の対象外。#170 Overprint Liner のまま）</p></div>`;
      return;
    }
    if (st.panel.kind === "detail") return renderDetail(el, st.panel);
    return renderEditor(el, st.panel.ses);
  }
  function backLabel() { return `${nf(results.length)}曲の一覧に戻る`; }

  // --- detail
  function yearFacts(s) {
    if (!s) return { label: "—", note: "" };
    if (s.metadata_status === "pending" && s.manual.year.mode !== "unset" && s.manual.year.mode !== "set") return { label: "制作年 読み込み中", note: "" };
    const y = s.effective.find((t) => t.kind === "year");
    if (y) return { label: `${y.value}年`, note: s.manual.year.mode === "set" ? "指定" : "" };
    if (s.manual.year.mode === "unset") return { label: "制作年なし", note: "固定" };
    return { label: "制作年なし", note: { conflict: "候補が食い違い", invalid: "読めない値", future: "未来の年" }[s.year_status] || "" };
  }
  const ORIGIN = { embedded: "ファイル", manual: "手動", both: "ファイルと手動" };
  const SEM = { recording: "録音日", generic: "日付", release: "発売日", original: "元の発売日" };
  function candidateRows(s) {
    return s.candidates.map((c) => {
      const y = Number(c.raw_value);
      const bad = !Number.isInteger(y) || y < 1000 ? "読めない値" : y > S.NOW_YEAR ? "未来の年" : "";
      return { c, y: bad ? null : y, bad, sem: SEM[c.semantic] || c.semantic };
    });
  }
  function renderDetail(el, p) {
    const r = D.tracks[p.id], s = stateOfRow(r);
    const yf = yearFacts(s);
    const tags = s ? s.effective.filter((t) => t.kind === "tag") : [];
    const group = otherNamesakes(r);
    const copies = r.content_hash ? (sameHash.get(r.content_hash) || []).filter((i) => i !== r.id) : [];
    const ident = [];
    if (group.length) ident.push(`<p>同じ名前の別のファイル：${group.map((i) => { const o = D.tracks[i]; return `<button type="button" class="link" data-act="open" data-id="${i}">${o.fmt.toUpperCase()}・${fmtDur(o.dur)}</button>`; }).join("、")}。タグは別々です。</p>`);
    if (copies.length) ident.push(`<p>同じ内容のコピーが ${copies.length + 1}件あります。タグは共有されます。</p>`);
    if (!r.content_hash) ident.push(`<p>このファイルはまだ識別できていません。識別が済むまでタグは編集できません。</p>`);
    if (s && s.metadata_status === "pending") ident.push(`<p>ファイルの情報を読み込み中です。制作年がないかどうかはまだ分かりません。</p>`);
    const conflict = s && s.manual.year.mode === "auto" && ["conflict", "invalid", "future"].includes(s.year_status);
    const LIMIT = 12;
    const many = tags.length > LIMIT;
    const q = low(p.tagQ || "");
    const visTags = p.tagsOpen ? tags.filter((t) => !q || low(t.value).includes(q)) : tags.slice(0, LIMIT);
    const ro = S.isReadOnly();
    el.setAttribute("aria-labelledby", "pTitle");
    el.innerHTML = `<div class="panel">
      <div class="p-head"><button type="button" class="p-back" data-act="closePanel">${ICON.back}<span>${esc(backLabel())}</span></button>${destStrip()}</div>
      <div class="p-body">
        <h2 class="p-title${r.title ? "" : " is-bare"}" id="pTitle" tabindex="-1">${esc(titleOf(r))}${r.version ? ` <span class="r-ver">(${esc(r.version)})</span>` : ""}</h2>
        <p class="p-artist${r.artist ? "" : " is-bare"}">${esc(r.artist || "アーティスト不明")}</p>
        <p class="p-facts"><span>${fmtDur(r.dur)}</span><span>${r.fmt.toUpperCase()}</span><span>${esc(yf.label)}${yf.note ? `<small>（${esc(yf.note)}）</small>` : ""}</span></p>
        ${ident.length ? `<div class="p-ident">${ident.join("")}</div>` : ""}
        ${conflict ? `<div class="p-warn"><p>${s.year_status === "conflict" ? `ファイルの制作年が食い違っています（${candidateRows(s).filter((x) => x.y).map((x) => x.y).filter((v, i, a) => a.indexOf(v) === i).join("・")}）。` : s.year_status === "future" ? "ファイルの制作年が未来の年です。" : "ファイルの制作年が読めません。"}</p>${r.content_hash && !ro ? `<button type="button" class="link" data-act="editYear">年を選ぶ</button>` : ""}</div>` : ""}
        <h3 class="p-h">タグ <span class="soft">${tags.length}</span></h3>
        ${tags.length ? `${p.tagsOpen && tags.length > 24 ? `<div class="entry-field small"><input id="detailTagQ" type="search" value="${esc(p.tagQ || "")}" placeholder="この曲のタグを絞り込む" aria-label="この曲のタグを絞り込む（${tags.length}件）"></div>` : ""}
          <ul class="chips is-static" aria-label="タグ">${visTags.map((t) => `<li class="chip">${esc(t.value)}</li>`).join("")}</ul>
          ${p.tagsOpen && q && !visTags.length ? `<p class="soft">「${esc(p.tagQ)}」を含むタグはありません。</p>` : ""}
          ${many ? `<button type="button" class="link" data-act="detailTags" aria-expanded="${!!p.tagsOpen}">${p.tagsOpen ? "先頭の12件だけ表示" : `ほか ${tags.length - LIMIT}件をすべて表示`}</button>` : ""}`
          : `<p class="soft">タグはありません。</p>`}
        <div class="p-acts">
          <button type="button" class="btn" data-act="edit"${r.content_hash && !ro ? "" : " disabled"}${!r.content_hash ? ' aria-describedby="noIdWhy"' : ""}>タグと年を編集</button>
          <button type="button" class="btn-line" data-act="addQueue" data-id="${r.id}" data-from="detail">再生待ちに追加</button>
        </div>
        ${fbHtml("detail")}
        ${!r.content_hash ? `<p class="soft" id="noIdWhy">識別できていない曲は編集できません。</p>` : ro ? `<p class="soft">タグ記録が読み取り専用のため、今は編集できません。</p>` : ""}
        <details class="tech"${p.techOpen ? " open" : ""}><summary data-act="techToggle">ファイルとタグの出所</summary>
          <dl class="kv">
            <dt>ファイル</dt><dd><code>${esc(r.path)}</code> <button type="button" class="link" data-act="copyPath">パスをコピー</button>${fbHtml("tech")}</dd>
            <dt>内容の識別</dt><dd>${r.content_hash ? `<code>${esc(r.content_hash.slice(0, 10))}</code>${copies.length ? `（同じ内容 ${copies.length + 1}件：${copies.map((i) => `<code>${esc(D.tracks[i].path)}</code>`).join("、")}）` : ""}` : "未確定"}</dd>
            ${s ? `<dt>制作年の決め方</dt><dd>${{ auto: "ファイルに従う", set: `指定（${s.manual.year.value}年）`, unset: "年なしに固定" }[s.manual.year.mode]}</dd>
            <dt>ファイルの年の候補</dt><dd>${s.candidates.length ? `<ul class="plain">${candidateRows(s).map((x) => `<li>${esc(x.sem)} <code>${esc(x.c.raw_key)}</code> ${esc(x.c.raw_value)}${x.bad ? `（${x.bad}）` : ""}</li>`).join("")}</ul>` : "なし"}${s.diagnostics.length ? `<p class="soft">${s.year_status === "conflict" ? "同じ優先度の候補が食い違うため、自動では決めていません。" : s.year_status === "future" ? "未来の年は自動では使いません。" : "読めない値は自動では使いません。"}</p>` : ""}</dd>
            <dt>タグの出所</dt><dd>${tags.length ? `<ul class="plain origins">${tags.map((t) => `<li><span>${esc(t.value)}</span><span class="soft">${ORIGIN[t.origin]}</span></li>`).join("")}</ul>` : "なし"}
              ${s.manual.suppressed_auto_tags.length ? `<p class="soft">外したファイルのタグ：${s.manual.suppressed_auto_tags.map(esc).join("、")}（音源ファイルは書き換えていません）</p>` : ""}</dd>` : ""}
          </dl>
        </details>
      </div></div>`;
  }

  // --- editor session
  // The session freezes targets (path + hash) and the revision when it opens (docs/track-tags.md).
  function openEditor(ids, opts = {}) {
    const rows = ids.map((i) => D.tracks[i]);
    const targets = rows.filter((r) => r.content_hash);
    const hashes = [...new Set(targets.map((r) => r.content_hash))];
    const ses = {
      batch: !!opts.batch, originId: opts.originId ?? ids[0], from: opts.from || "detail",
      ids: targets.map((r) => r.id),
      targets: targets.map((r) => ({ path: r.path, expected_hash: r.content_hash, id: r.id })),
      hashes, revision: S.revision(),
      base: Object.fromEntries(hashes.map((h) => [h, S.stateOf(h)])),
      draft: { add: new Map(), remove: new Map(), year: null },
      status: S.isReadOnly() ? "readonly" : "editing", err: null, msg: "",
      yearOpen: !!opts.yearOpen, tagQ: "", showAll: false, onlyChanges: false, menu: null, other: null,
      excluded: opts.excluded || [],
    };
    st.panel = { kind: "edit", ses };
    if (st.fb?.at === "detail" || st.fb?.at === "tech") st.fb = null;
    render();
    const f = opts.yearOpen ? $("side").querySelector("[name=ymode]:checked") || $("side").querySelector("[name=ymode]") : $("tagIn");
    if (f) f.focus();
  }
  function sesTags(ses) {
    // per tag key: value, rows having it (by displayed target rows), origin of a single target
    const m = new Map();
    for (const t of ses.targets) {
      const s = ses.base[t.expected_hash];
      for (const e of s.effective) if (e.kind === "tag") {
        if (!m.has(e.key)) m.set(e.key, { key: e.key, value: e.value, n: 0, origin: e.origin });
        m.get(e.key).n++;
      }
    }
    return [...m.values()];
  }
  function suppressedOf(ses) {
    if (ses.batch) return [];
    const s = ses.base[ses.targets[0].expected_hash];
    const eff = new Set(s.effective.map((e) => e.key));
    return s.manual.suppressed_auto_tags.filter((v) => !eff.has(`tag:${fold(v)}`) && s.embedded.some((g) => fold(g) === fold(v)));
  }
  function yearLabelOf(s, mode) {
    // what the effective year would be under a mode (for "old → new")
    if (mode.mode === "set") return `${mode.value}年`;
    if (mode.mode === "unset") return "年なし（固定）";
    if (s.metadata_status === "pending") return "読み込み中";
    if (s.auto_year) return `${s.auto_year}年`;
    return `年なし${{ conflict: "（候補が食い違い）", invalid: "（読めない値）", future: "（未来の年）" }[s.year_status] || ""}`;
  }
  function currentYearLabel(s) {
    const y = s.effective.find((t) => t.kind === "year");
    if (y) return `${y.value}年`;
    return yearLabelOf(s, s.manual.year);
  }
  function diffOf(ses) {
    const lines = [];
    const total = ses.targets.length;
    const tags = new Map(sesTags(ses).map((t) => [t.key, t]));
    for (const [k, v] of ses.draft.add) {
      const have = tags.get(k)?.n || 0;
      lines.push({ sign: "+", text: v, scope: ses.batch ? (have ? `あと${total - have}曲に` : `${total}曲に`) : "" });
    }
    for (const [k, v] of ses.draft.remove) {
      const have = tags.get(k)?.n || 0;
      lines.push({ sign: "−", text: v, scope: ses.batch ? `${have}曲から` : "", embedded: ["embedded", "both"].includes(tags.get(k)?.origin) || ses.batch });
    }
    let year = null;
    if (ses.draft.year) {
      if (ses.batch) year = `制作年 → ${ses.draft.year.mode === "set" ? `${ses.draft.year.value}年（指定）` : ses.draft.year.mode === "unset" ? "年なし（固定）" : "ファイルに従う"}（${total}曲）`;
      else { const s = ses.base[ses.targets[0].expected_hash]; year = `制作年 ${currentYearLabel(s)} → ${yearLabelOf(s, ses.draft.year)}${ses.draft.year.mode === "auto" ? "（ファイルに従う）" : ses.draft.year.mode === "set" ? "（指定）" : ""}`; }
    }
    return { lines, year, n: lines.length + (year ? 1 : 0) };
  }
  function tagLimitLeft(ses) {
    if (ses.batch) return Infinity;
    const s = ses.base[ses.targets[0].expected_hash];
    const n = s.effective.filter((t) => t.kind === "tag").length + ses.draft.add.size - ses.draft.remove.size;
    return S.MAX_TAGS - n;
  }
  function tagSuggestions(ses, raw) {
    const q = norm(raw), ql = q.toLowerCase();
    if (!q) return [];
    const have = new Map(sesTags(ses).map((t) => [t.key, t]));
    const out = [];
    const exactKey = `tag:${fold(q)}`;
    const lib = tagList.filter((t) => t.l.includes(ql)).sort((a, b) => (b.l === ql) - (a.l === ql) || (b.l.startsWith(ql)) - (a.l.startsWith(ql)) || b.count - a.count).slice(0, 6);
    // Existing tags come first; creating a tag is the last option and is never the default
    // while an existing tag also matches (#199 B: "コー" must not become a tag by a stray Enter).
    for (const t of lib) {
      const h = have.get(t.key);
      const state = ses.draft.add.has(t.key) ? "added" : ses.draft.remove.has(t.key) ? "removed" : h && (!ses.batch || h.n === ses.targets.length) ? "has" : "";
      out.push({ kind: "lib", value: t.label, key: t.key, count: t.count, state, part: ses.batch && h ? h.n : 0 });
    }
    if (!countByKey.has(exactKey) && !have.has(exactKey) && !ses.draft.add.has(exactKey)) out.push({ kind: "new", value: q, key: exactKey });
    return out;
  }
  function pickTagOption(ses, i) {
    const it = ses.sug?.[i];
    if (!it) return;
    ses.note = "";
    if (it.state === "has") { ses.msg = `「${it.value}」はすでに付いています。`; render(); $("tagIn")?.focus(); return; }
    if (it.state === "added") { ses.tagQ = ""; ses.sug = []; render(); $("tagIn")?.focus(); return; }
    addTag(ses, it.value);
  }
  function defaultTagActive(sug) {
    const lib = sug.findIndex((x) => x.kind === "lib" && x.state !== "has");
    if (lib >= 0) return lib;
    if (sug.some((x) => x.kind === "lib")) return -1; // only tags already on the track match: no default
    return sug.findIndex((x) => x.kind === "new");
  }
  function addTag(ses, value) {
    const v = S.clean(value);
    if (!v) return;
    if ([...v].length > S.MAX_SCALARS) { ses.msg = `タグは${S.MAX_SCALARS}文字までです（いま${[...v].length}文字）。`; return render(); }
    const key = `tag:${fold(v)}`;
    if (ses.draft.remove.has(key)) { ses.draft.remove.delete(key); ses.msg = ""; ses.note = `「${v}」を外す予定を取り消しました。`; announce(ses.note); }
    else {
      const have = sesTags(ses).find((t) => t.key === key);
      if (have && (!ses.batch || have.n === ses.targets.length)) { ses.msg = `「${have.value}」はすでに付いています。`; return render(); }
      const sup = suppressedOf(ses).find((x) => fold(x) === fold(v));
      if (tagLimitLeft(ses) <= 0 && !sup) { ses.msg = `タグは1曲${S.MAX_TAGS}件までです。追加するには、先にどれかを外してください。`; return render(); }
      const shown = sup || (labelByKey.get(key) && fold(labelByKey.get(key)) === fold(v) ? labelByKey.get(key) : v);
      ses.draft.add.set(key, shown);
      ses.msg = "";
      ses.note = `「${shown}」を${countByKey.has(key) || sup ? "" : "新しいタグとして"}追加する予定にしました。保存するまで確定しません。`;
      announce(ses.note);
    }
    ses.tagQ = ""; ses.sug = [];
    render();
    const i = $("tagIn"); if (i) i.focus();
  }
  function toggleTag(ses, key) {
    const t = sesTags(ses).find((x) => x.key === key);
    ses.msg = "";
    if (ses.draft.add.has(key)) { ses.note = `「${ses.draft.add.get(key)}」の追加を取り消しました。`; ses.draft.add.delete(key); announce(ses.note); }
    else if (ses.draft.remove.has(key)) { ses.draft.remove.delete(key); ses.note = `「${t.value}」を外す予定を取り消しました。`; announce(ses.note); }
    else if (ses.batch && t.n < ses.targets.length) { ses.menu = key; }
    else { ses.draft.remove.set(key, t.value); ses.note = `「${t.value}」を外す予定にしました。保存するまで確定しません。`; announce(ses.note); }
    render();
    const b = $("side").querySelector(`.chip-btn[data-k="${CSS.escape(key)}"]`) || $("side").querySelector(`.menu button`);
    if (ses.menu) { const m = $("side").querySelector(".menu button"); if (m) m.focus(); } else if (b) b.focus();
  }
  function setYear(ses, mode) {
    const s = ses.targets.length === 1 && !ses.batch ? ses.base[ses.targets[0].expected_hash] : null;
    if (!mode) ses.draft.year = null;
    else if (s && mode.mode === s.manual.year.mode && (mode.mode !== "set" || mode.value === s.manual.year.value)) ses.draft.year = null;
    else ses.draft.year = mode;
    render();
  }

  function renderEditor(el, ses) {
    const first = D.tracks[ses.targets[0].id];
    const s1 = !ses.batch ? ses.base[ses.targets[0].expected_hash] : null;
    const tags = sesTags(ses);
    const total = ses.targets.length;
    const diff = diffOf(ses);
    const locked = ["saving", "readonly", "identity"].includes(ses.status) || (ses.status === "error" && ses.err === "stale_revision");
    const editLocked = ["saving", "readonly", "identity"].includes(ses.status);
    // tag list
    const LIMIT = 24;
    const q = low(ses.tagQ);
    let list = tags.map((t) => ({ ...t, st: ses.draft.add.has(t.key) ? "added" : ses.draft.remove.has(t.key) ? "removed" : "" }));
    for (const [k, v] of ses.draft.add) if (!tags.some((t) => t.key === k)) list.unshift({ key: k, value: v, n: 0, st: "added", fresh: true });
    const changedN = list.filter((t) => t.st).length;
    if (ses.onlyChanges) list = list.filter((t) => t.st);
    if (q) list = list.filter((t) => low(t.value).includes(q));
    const big = tags.length > LIMIT;
    const vis = big && !ses.showAll && !q && !ses.onlyChanges ? [...list.filter((t) => t.st), ...list.filter((t) => !t.st).slice(0, LIMIT - Math.min(LIMIT, list.filter((t) => t.st).length))] : list;
    const sup = suppressedOf(ses);
    const sugg = ses.sug || [];
    const left = tagLimitLeft(ses);
    const chip = (t) => {
      const mixed = ses.batch && !t.fresh && t.n < total;
      const label = t.st === "added" ? `${t.value} の追加を取り消す` : t.st === "removed" ? `${t.value} を戻す` : mixed ? `${t.value}（${t.n}/${total}曲）の変え方を選ぶ` : ses.batch ? `${t.value} を${total}曲から外す` : `${t.value} を外す`;
      const cnt = ses.batch && !t.fresh ? `<small>${t.n}/${total}</small>` : ses.batch && t.fresh ? `<small>${total}曲に</small>` : "";
      return `<li class="chip chip-${t.st || "keep"}${mixed ? " is-mixed" : ""}"><button type="button" class="chip-btn" data-act="chip" data-k="${esc(t.key)}" aria-label="${esc(label)}"${mixed ? ` aria-haspopup="menu" aria-expanded="${ses.menu === t.key}"` : ""}${editLocked ? " disabled" : ""}>
        ${t.st === "added" ? '<span class="sign" aria-hidden="true">＋</span>' : t.st === "removed" ? '<span class="sign" aria-hidden="true">−</span>' : ""}<span class="chip-v">${esc(t.value)}</span>${cnt}<span class="chip-act" aria-hidden="true">${t.st === "removed" ? "戻す" : mixed ? "▾" : "×"}</span></button>
        ${ses.menu === t.key ? `<div class="menu" role="menu" aria-label="${esc(t.value)} の変え方">
          <button type="button" role="menuitem" data-act="mixAdd" data-k="${esc(t.key)}">全曲に付ける <span>あと${total - t.n}曲</span></button>
          <button type="button" role="menuitem" data-act="mixRemove" data-k="${esc(t.key)}">全曲から外す <span>${t.n}曲から</span></button>
          <button type="button" role="menuitem" data-act="mixKeep" data-k="${esc(t.key)}">変えない</button></div>` : ""}</li>`;
    };
    // banners: one place for every state that changes what Save can do
    const banner = (() => {
      const nameOf = (id) => esc(titleOf(D.tracks[id]));
      switch (ses.status) {
        case "readonly": return `<div class="banner b-block" role="alert"><p><b>タグ記録が読み取り専用です。</b>今は保存できません（記録ファイルが読めない形式か、書き込みが許可されていません）。表示と確認だけできます。</p></div>`;
        case "identity": return `<div class="banner b-block" role="alert"><p><b>「${nameOf(ses.identityId)}」のファイルの内容が変わりました。</b>別のファイルに置き換わった可能性があるため、この下書きは適用できません。どの曲にも保存していません。</p><div class="b-acts"><button type="button" class="btn-line" data-act="cancel">閉じて最新を見る</button></div></div>`;
        case "error":
          if (ses.err === "stale_revision") return `<div class="banner b-warn" role="alert"><p><b>この編集を開いた後に、他の操作でタグが変わりました。</b>最新を読み込むまで保存できません。下書きはそのまま残ります。</p><div class="b-acts"><button type="button" class="btn" data-act="reload">最新を読み込む</button></div></div>`;
          if (ses.err === "persist_failed") return `<div class="banner b-warn" role="alert"><p><b>保存できませんでした。</b>タグ記録に書き込めませんでした。何も変わっていません。下書きはそのままです。</p><div class="b-acts"><button type="button" class="btn" data-act="save">もう一度保存</button></div></div>`;
          if (ses.err === "busy") return `<div class="banner b-warn" role="alert"><p><b>別の保存がまだ終わっていません。</b>少し待ってから、もう一度保存してください。下書きはそのままです。</p><div class="b-acts"><button type="button" class="btn" data-act="save">もう一度保存</button></div></div>`;
          return `<div class="banner b-warn" role="alert"><p><b>保存できない入力です。</b>${esc(ses.errMsg || "")}</p></div>`;
        default:
          if (ses.other) return `<div class="banner b-info" role="status"><p><b>最新を読み込みました。</b>他の操作で変わった内容：${esc(ses.other)}。あなたの下書きはその上に重ねています。</p></div>`;
          return "";
      }
    })();
    // year
    const yearBlock = (() => {
      const cur = ses.batch ? (() => { const ys = new Set(ses.targets.map((t) => currentYearLabel(ses.base[t.expected_hash]))); return ys.size === 1 ? [...ys][0] : "曲によって異なる"; })() : currentYearLabel(s1);
      const how = ses.batch ? "" : { auto: "ファイルから", set: "指定", unset: "固定" }[s1.manual.year.mode];
      const pend = !ses.batch && s1.metadata_status === "pending" && s1.manual.year.mode === "auto";
      const changed = ses.draft.year ? `<b class="y-new">→ ${esc(ses.batch ? diff.year.replace(/^制作年 → /, "") : yearLabelOf(s1, ses.draft.year))}</b>` : "";
      if (!ses.yearOpen) return `<div class="y-line"><span class="y-k">制作年</span><span class="y-v">${esc(cur)}${how ? `<small>（${how}）</small>` : ""} ${changed}</span><button type="button" class="link" data-act="yearOpen" aria-expanded="false"${editLocked ? " disabled" : ""}>変える</button></div>${pend ? `<p class="soft y-pend">ファイルを読み込み中です。「制作年なし」の検索にはまだ含まれません。</p>` : ""}`;
      const m = ses.draft.year || (ses.batch ? null : s1.manual.year);
      const val = (mode) => (m ? m.mode === mode : mode === "keep");
      const cands = ses.batch ? [] : candidateRows(s1);
      const autoText = ses.batch ? "各曲のファイルの年" : s1.metadata_status === "pending" ? "読み込み中" : s1.auto_year ? `${s1.auto_year}年` : { conflict: "なし（候補が食い違い）", invalid: "なし（読めない値）", future: "なし（未来の年）" }[s1.year_status] || "なし（ファイルに年がない）";
      return `<fieldset class="y-box"><legend class="y-k">制作年 <small class="soft">いま ${esc(cur)}</small></legend>
        ${ses.batch ? `<label class="y-opt"><input type="radio" name="ymode" value="keep"${val("keep") ? " checked" : ""}${editLocked ? " disabled" : ""}> 変えない <span>曲ごとの年のまま</span></label>` : ""}
        <label class="y-opt"><input type="radio" name="ymode" value="auto"${val("auto") ? " checked" : ""}${editLocked ? " disabled" : ""}> ファイルに従う <span>${esc(autoText)}</span></label>
        <label class="y-opt"><input type="radio" name="ymode" value="set"${val("set") ? " checked" : ""}${editLocked ? " disabled" : ""}> 年を指定 <input type="text" inputmode="numeric" maxlength="4" class="y-in" id="yIn" aria-label="指定する年（1000〜${S.NOW_YEAR}）" value="${m && m.mode === "set" ? m.value : ""}" placeholder="2015"${editLocked ? " disabled" : ""}></label>
        <label class="y-opt"><input type="radio" name="ymode" value="unset"${val("unset") ? " checked" : ""}${editLocked ? " disabled" : ""}> 年なしに固定 <span>ファイルの年を使わない</span></label>
        ${ses.yErr ? `<p class="y-err" role="alert">${esc(ses.yErr)}</p>` : ""}
        ${cands.length ? `<div class="y-cands"><p class="soft">ファイルにある年（選ぶと「指定」になります）</p><ul class="plain">${cands.map((x) => `<li><button type="button" class="cand" data-act="cand" data-y="${x.y ?? ""}"${x.y && !editLocked ? "" : " disabled"}><span>${esc(x.sem)}</span><b>${esc(x.c.raw_value)}</b>${x.bad ? `<small>${x.bad}・選べません</small>` : ""}</button></li>`).join("")}</ul>${s1.year_status === "conflict" ? `<p class="soft">同じ優先度の候補が食い違うため、ファイルに従うと年なしになります。</p>` : ""}</div>` : ""}
        <button type="button" class="link" data-act="yearClose">閉じる</button></fieldset>`;
    })();
    const targetsBlock = ses.batch ? `<details class="targets"><summary>対象 ${total}曲・保存されるデータ ${ses.hashes.length}件${ses.excluded.length ? `・除いた ${ses.excluded.length}曲` : ""}</summary>
        <p class="soft">開いた時点の曲に固定しています。検索を変えても増減しません。同じ内容のコピーは1件のデータを共有します。</p>
        <ul class="plain t-list">${ses.targets.map((t) => { const r = D.tracks[t.id]; return `<li>${esc(titleOf(r))} <span class="soft">${r.fmt.toUpperCase()}${sameHash.get(t.expected_hash)?.length > 1 ? "・コピーと共有" : ""}</span></li>`; }).join("")}</ul>
        ${ses.excluded.length ? `<p class="soft">除いた曲：${ses.excluded.map((x) => `${esc(titleOf(D.tracks[x.id]))}（${esc(x.why)}）`).join("、")}</p>` : ""}</details>` : "";
    const embeddedNote = diff.lines.some((l) => l.sign === "−" && l.embedded) ? `<p class="d-note">ファイルにあるタグを外しても、音源ファイルは書き換えません。このプレイヤーの分類からだけ外します。</p>` : "";
    const sharedNote = !ses.batch && sameHash.get(ses.targets[0].expected_hash)?.length > 1 ? `同じ内容のコピー ${sameHash.get(ses.targets[0].expected_hash).length}件にも反映されます。` : ses.batch ? `${total}曲（保存されるデータ ${ses.hashes.length}件）。` : "";
    el.setAttribute("aria-labelledby", "eTitle");
    el.innerHTML = `<div class="panel editor${ses.status === "saving" ? " is-saving" : ""}">
      <div class="p-head"><button type="button" class="p-back" data-act="cancel">${ICON.back}<span>やめる</span></button>${destStrip()}</div>
      <div class="p-body">
        <h2 class="p-title-s" id="eTitle" tabindex="-1">${ses.batch ? `${total}曲のタグと年を編集` : "タグと年を編集"}</h2>
        ${ses.batch ? targetsBlock : `<p class="p-sub">${esc(titleOf(first))}${first.version ? ` (${esc(first.version)})` : ""} <span class="soft">${first.fmt.toUpperCase()}</span></p>`}
        <section class="e-sec" aria-labelledby="tagsH">
          <h3 class="p-h" id="tagsH">タグ <span class="soft">${ses.batch ? `${tags.length}種類` : `${tags.length + ses.draft.add.size - ses.draft.remove.size}件${left < 16 ? `・あと${left}件まで` : ""}`}</span></h3>
          <div class="entry tag-entry">
            <label class="entry-field small"><input id="tagIn" type="search" autocomplete="off" spellcheck="false" enterkeyhint="done" maxlength="${S.MAX_SCALARS + 8}" value="${esc(ses.tagQ)}"
              placeholder="${tags.length > LIMIT ? `タグを探す・追加する（${tags.length}件から）` : "タグを追加する"}" aria-label="タグを探す・追加する" role="combobox" aria-autocomplete="list" aria-controls="tagSug" aria-expanded="${sugg.length > 0}"${sugg.length && ses.sugActive >= 0 ? ` aria-activedescendant="tsg${ses.sugActive}"` : ""}${editLocked ? " disabled" : ""}></label>
            ${sugg.length ? `<div class="pop suggest tag-suggest" id="tagSug" role="listbox" aria-label="タグの候補">${sugg.map((x, i) => `<div class="sg${i === ses.sugActive ? " is-active" : ""}${x.kind === "new" ? " sg-new" : ""}" role="option" id="tsg${i}" data-i="${i}" data-kind="${x.kind}" aria-selected="${i === ses.sugActive}" aria-label="${esc(x.kind === "new" ? `新しいタグ「${x.value}」を作って追加` : `${x.value}${x.state === "has" ? "、すでに付いています" : x.state === "added" ? "、追加予定" : x.state === "removed" ? "、戻す" : `、${nf(x.count)}曲で使用、追加`}`)}"${x.state === "has" ? ' aria-disabled="true"' : ""}>
                <span class="sg-kind">${x.kind === "new" ? "新しく作る" : x.state === "has" ? "付いている" : x.state === "removed" ? "戻す" : x.state === "added" ? "追加予定" : "追加"}</span><span class="sg-val">${esc(x.value)}${x.part ? `<span class="sg-sub">${x.part}/${total}曲に付いている・選ぶと全曲に</span>` : ""}${x.kind === "new" && sugg.some((y) => y.kind === "lib") ? `<span class="sg-sub">上の既存のタグとは別の、新しいタグになります</span>` : ""}</span><span class="sg-n">${x.kind === "new" ? "新しいタグ" : `${nf(x.count)}曲`}</span></div>`).join("")}</div>` : ""}
          </div>
          ${ses.msg ? `<p class="e-msg" role="alert">${esc(ses.msg)}</p>` : ses.note ? `<p class="e-note">${esc(ses.note)}</p>` : ""}
          ${big ? `<div class="seg" role="group" aria-label="表示するタグ">${big ? `<button type="button" data-act="onlyOff" aria-pressed="${!ses.onlyChanges}">すべて ${tags.length}</button>` : ""}${changedN ? `<button type="button" data-act="onlyOn" aria-pressed="${ses.onlyChanges}">変更だけ ${changedN}</button>` : ""}</div>` : ""}
          ${q && tags.length > LIMIT ? `<p class="soft e-find">「${esc(ses.tagQ)}」を含むタグ ${list.length}件${list.length ? "" : "。候補の「新しく作る」で新しいタグとして追加できます"}</p>` : ""}
          <ul class="chips" aria-label="タグ（押すと外す・戻す）">${vis.map(chip).join("")}</ul>
          ${!tags.length && !ses.draft.add.size ? `<p class="soft">まだタグはありません。上の欄から追加できます。</p>` : ""}
          ${big && !ses.showAll && !q && !ses.onlyChanges && list.length > vis.length ? `<button type="button" class="link" data-act="showAll">ほか ${list.length - vis.length}件をすべて表示</button>` : ""}
          ${big && ses.showAll && !q ? `<button type="button" class="link" data-act="showLess">先頭の${LIMIT}件だけ表示</button>` : ""}
          ${sup.length ? `<details class="sup"><summary>外したファイルのタグ ${sup.length}件</summary><p class="soft">音源ファイルにあるが、このプレイヤーでは外しているタグ。押すと戻す予定になります。</p><ul class="chips">${sup.map((v) => { const k = `tag:${fold(v)}`; const on = ses.draft.add.has(k); return `<li class="chip ${on ? "chip-added" : "chip-sup"}"><button type="button" class="chip-btn" data-act="${on ? "chip" : "restore"}" data-k="${esc(k)}" data-v="${esc(v)}" aria-label="${esc(v)} を${on ? "戻す予定を取り消す" : "戻す"}"${editLocked ? " disabled" : ""}>${on ? '<span class="sign" aria-hidden="true">＋</span>' : ""}<span class="chip-v">${esc(v)}</span><span class="chip-act" aria-hidden="true">${on ? "×" : "戻す"}</span></button></li>`; }).join("")}</ul></details>` : ""}
        </section>
        <section class="e-sec" aria-label="制作年">${yearBlock}</section>
      </div>
      <div class="p-foot">
        ${banner}
        <div class="diff" aria-live="polite">
          <p class="d-h">${diff.n ? `保存する変更 <b>${diff.n}件</b>` : "変更なし"}</p>
          ${diff.n ? `<ul class="d-list">${diff.lines.map((l) => `<li class="d-${l.sign === "+" ? "add" : "rm"}"><span aria-hidden="true">${l.sign}</span><span class="vh">${l.sign === "+" ? "追加" : "外す"}</span><span class="d-v">${esc(l.text)}</span>${l.scope ? `<small>${esc(l.scope)}</small>` : ""}</li>`).join("")}${diff.year ? `<li class="d-year">${esc(diff.year)}</li>` : ""}</ul>` : ""}
          ${embeddedNote}
          ${diff.n ? `<p class="d-dest">保存先：このプレイヤーのタグ記録。${esc(sharedNote)}</p>` : ""}
        </div>
        <div class="f-acts">
          <button type="button" class="btn-quiet" data-act="cancel">やめる</button>
          <button type="button" class="btn" data-act="save"${!diff.n || locked ? " disabled" : ""} aria-keyshortcuts="Control+Enter">${ses.status === "saving" ? "保存中…" : ses.batch ? `${total}曲に保存` : "保存"}</button>
        </div>
      </div></div>`;
  }

  async function save(ses) {
    const diff = diffOf(ses);
    if (!diff.n || ["saving", "readonly", "identity"].includes(ses.status) || (ses.status === "error" && ses.err === "stale_revision")) return;
    const req = {
      targets: ses.targets.map(({ path, expected_hash }) => ({ path, expected_hash })),
      expected_revision: ses.revision,
      patch: { ...(ses.draft.year ? { year_change: { ...ses.draft.year } } : {}), add: [...ses.draft.add.values()], remove: [...ses.draft.remove.values()] },
    };
    window.__lastRequest = JSON.parse(JSON.stringify(req));
    ses.status = "saving"; ses.other = null; render();
    await new Promise((r) => setTimeout(r, window.__fast ? 0 : 300));
    try {
      const res = S.update(req);
      rebuildIndex();
      const m = matcher(filterOf());
      for (const t of ses.targets) for (const id of sameHash.get(t.expected_hash) || [t.id]) if (results.includes(id) && !m(id)) st.kept.add(id);
      const summary = [...diff.lines.map((l) => `${l.sign}${l.text}`), ...(diff.year ? [diff.year.replace(/^制作年 /, "年 ")] : [])].join(" ");
      const msg = res.changed === 0 ? "変更はありませんでした。保存済みの内容と同じです。" : `保存しました：${summary}${ses.batch ? `（${ses.targets.length}曲・データ ${res.changed}件）` : ""}`;
      window.__lastResult = res;
      closeEditor(true);
      feedback(ses.batch ? { at: "row", id: ses.originId, msg } : { at: "detail", msg });
      if (!ses.batch) $("pTitle")?.focus(); else focusRow(ses.originId);
    } catch (e) {
      const wasShown = new Set(results);
      rebuildIndex(); // the library may have moved (a replaced file); the editor keeps its frozen targets
      for (const t of ses.targets) if (wasShown.has(t.id)) st.kept.add(t.id); // rows stay where the user left them
      ses.status = e.code === "identity_changed" ? "identity" : e.code === "store_read_only" ? "readonly" : "error";
      ses.err = e.code; ses.errMsg = e.message;
      if (e.code === "identity_changed") ses.identityId = ses.targets.find((t) => D.tracks[t.id].content_hash !== t.expected_hash)?.id ?? ses.targets[0].id;
      window.__lastError = e.code;
      render();
      const b = $("side").querySelector(".banner .btn, .banner .btn-line") || $("eTitle"); if (b) b.focus();
    }
  }
  function reload(ses) {
    // Reload only if every original target still has the same hash; never adopt a replacement.
    const moved = ses.targets.find((t) => D.tracks[t.id].content_hash !== t.expected_hash);
    if (moved) { ses.status = "identity"; ses.identityId = moved.id; return render(); }
    rebuildIndex();
    const changes = [];
    for (const h of ses.hashes) {
      const a = new Map(ses.base[h].effective.map((e) => [e.key, e.value])), nb = S.stateOf(h), b = new Map(nb.effective.map((e) => [e.key, e.value]));
      for (const [k, v] of b) if (!a.has(k)) changes.push(`+${isYear(k) ? `${v}年` : v}`);
      for (const [k, v] of a) if (!b.has(k)) changes.push(`−${isYear(k) ? `${v}年` : v}`);
      ses.base[h] = nb;
    }
    ses.revision = S.revision();
    // drop draft entries the other change already made true
    for (const [k] of ses.draft.add) { const t = sesTags(ses).find((x) => x.key === k); if (t && t.n === ses.targets.length) ses.draft.add.delete(k); }
    ses.other = [...new Set(changes)].join(" ") || "（表示に関わる変更なし）";
    ses.status = S.isReadOnly() ? "readonly" : "editing"; ses.err = null;
    render();
    const b = $("side").querySelector("[data-act=save]"); if (b && !b.disabled) b.focus(); else $("eTitle")?.focus();
  }
  function closeEditor(saved) {
    const ses = st.panel.ses;
    if (ses.batch) { st.panel = null; st.sel = null; render(); focusRow(ses.originId); return; }
    st.panel = { kind: "detail", id: ses.originId };
    render();
    if (saved) $("pTitle")?.focus(); else $("side").querySelector("[data-act=edit]")?.focus();
  }
  function cancelEditor() {
    const ses = st.panel.ses;
    const diff = diffOf(ses);
    closeEditor(false);
    if (diff.n && ses.status !== "identity") {
      feedback({ at: ses.batch ? "row" : "detail", id: ses.batch ? ses.originId : undefined, msg: `編集をやめ、下書き（${diff.n}件の変更）を破棄しました。何も保存していません。`, retry: "draftBack", retryLabel: "下書きに戻る", ses });
      if (!ses.batch) $("side").querySelector("[data-act=edit]")?.focus();
    }
  }

  // ---------------------------------------------------------------- render
  function render() {
    computeResults();
    const sc = $("results").scrollTop;
    renderLine(); renderNotice(); renderSheet(); renderResults(); renderSide();
    $("results").scrollTop = sc;
    document.body.classList.toggle("sheet-open", st.sheet);
  }
  function focusRow(id) {
    if (id == null) return;
    let b = $("rows").querySelector(`.row-main[data-id="${id}"]`);
    if (!b) { const idx = results.indexOf(id); if (idx >= 0) { st.shown = Math.max(st.shown, idx + 20); renderResults(); b = $("rows").querySelector(`.row-main[data-id="${id}"]`); } }
    if (b) { b.focus({ preventScroll: true }); b.scrollIntoView({ block: "nearest" }); }
  }
  function openDetail(id) {
    st.lastRowId = id;
    if (st.fb && st.fb.at !== "row") st.fb = null;
    st.panel = { kind: "detail", id };
    render();
    $("pTitle").focus();
  }
  function closePanel() { const id = st.panel?.kind === "detail" ? st.panel.id : st.lastRowId; st.panel = null; render(); focusRow(id); }

  // ---------------------------------------------------------------- toast / announce
  function announce(msg) { const l = $("live"); l.textContent = ""; setTimeout(() => (l.textContent = msg), 20); }

  // ---------------------------------------------------------------- events
  $("q").addEventListener("input", onInput);
  $("q").addEventListener("focus", () => { if (st.q) onInput(); });
  $("q").addEventListener("keydown", (e) => {
    const n = st.sug.length;
    if (e.key === "ArrowDown" && n) { e.preventDefault(); st.sugActive = (st.sugActive + 1) % n; renderSuggest(); }
    else if (e.key === "ArrowUp" && n) { e.preventDefault(); st.sugActive = (st.sugActive - 1 + n) % n; renderSuggest(); }
    else if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      if (n) choose(st.sugActive);
    } else if (e.key === "Escape" && n) { e.preventDefault(); e.stopPropagation(); st.sug = []; renderSuggest(); }
    else if (e.key === "Backspace" && !$("q").value && (st.keys.length || st.text)) {
      const last = st.text ? "text" : st.keys[st.keys.length - 1]; dropKey(last);
    }
  });
  $("suggest").addEventListener("mousedown", (e) => e.preventDefault());
  $("side").addEventListener("mousedown", (e) => { if (e.target.closest(".tag-suggest")) e.preventDefault(); });
  $("suggest").addEventListener("click", (e) => { const o = e.target.closest(".sg"); if (o) choose(Number(o.dataset.i)); });
  document.addEventListener("click", (e) => {
    if (!e.target.closest("#entryWrap") && st.sug.length) { st.sug = []; renderSuggest(); }
    if (!e.target.closest("#rowMenu")) closeRowMenu();
    const ses = st.panel?.kind === "edit" ? st.panel.ses : null;
    if (ses && ses.sug?.length && !e.target.closest(".tag-entry")) { ses.sug = []; render(); }
    if (ses && ses.menu && !e.target.closest(".menu") && !e.target.closest(".is-mixed")) { ses.menu = null; render(); }
    const tagOpt = e.target.closest(".tag-suggest .sg");
    if (ses && tagOpt) { pickTagOption(ses, Number(tagOpt.dataset.i)); return; }
    const a = e.target.closest("[data-act]");
    if (!a || a.disabled) return;
    const act = a.dataset.act, id = a.dataset.id != null ? Number(a.dataset.id) : null, k = a.dataset.k;
    switch (act) {
      case "rmEdit": closeRowMenu(); st.lastRowId = id; st.panel = { kind: "detail", id }; openEditor([id], { originId: id }); break;
      case "rmOpen": closeRowMenu(); openDetail(id); break;
      case "term": openSheet(k); break;
      case "drop": dropKey(k); if (st.sheet) { const r = $("sheet").querySelector(".c-row button") || $("sheet").querySelector("h2"); r?.focus(); } else $("q").focus(); break;
      case "clear": clearAll(); $("q").focus(); break;
      case "sheet": st.sheet ? closeSheet() : openSheet(); break;
      case "sheetClose": closeSheet(); break;
      case "sheetDone": closeSheet(true); break;
      case "pause": togglePause(k); if (st.sheet) $("sheet").querySelector(`.c-row[data-k="${CSS.escape(k)}"] .c-pause`)?.focus(); else $("notice").querySelector("[data-fb] .link, [data-fb] button")?.focus(); break;
      case "pauseYears": { const before = snapshotQuery(); for (const y of st.keys.filter(isYear)) st.paused.add(y); render(); feedback({ at: "query", msg: `制作年の条件を止めました（外してはいません）。${nf(results.length)}曲。`, undo: before }); break; }
      case "modeAny": { const before = snapshotQuery(); st.mode = "any"; render(); feedback({ at: "query", msg: `つなぎ方を「どれか1つ」にしました。${nf(results.length)}曲。`, undo: before }); break; }
      case "fbUndo": { const fb = st.fb; if (fb?.undo) restoreQuery(fb.undo, "条件"); break; }
      case "fbClose": { const at = st.fb?.at; st.fb = null; render(); (at === "detail" ? $("pTitle") : at === "query" ? $("q") : null)?.focus(); break; }
      case "draftBack": { const ses = st.fb?.ses; if (!ses) break; st.fb = null; st.panel = { kind: "edit", ses }; ses.status = S.isReadOnly() ? "readonly" : ses.status === "saving" ? "editing" : ses.status; render(); $("eTitle")?.focus(); break; }
      case "open": if (st.sel) break; openDetail(id); break;
      case "selRowMain": case "selRow": { if (act === "selRow") e.stopPropagation(); st.sel.has(id) ? st.sel.delete(id) : st.sel.add(id); const sc = $("results").scrollTop; renderResults(); $("results").scrollTop = sc; $("rows").querySelector(`[data-act="${act}"][data-id="${id}"]`)?.focus(); break; }
      case "selStart": st.sel = new Set(); render(); break;
      case "selEnd": st.sel = null; render(); break;
      case "selQueue": { const n0 = st.dock.manual; st.dock.manual += st.sel.size; feedback({ at: "sel", msg: `${st.sel.size}曲を再生待ちの${n0 + 1}〜${st.dock.manual}曲目（自動選曲の前）に追加しました。` }); $("selbar").querySelector("[data-act=selQueue]")?.focus(); break; }
      case "batch": {
        const visible = new Set(results);
        const ids = [...st.sel].filter((i) => visible.has(i));
        const excluded = [...st.sel].filter((i) => !visible.has(i)).map((i) => ({ id: i, why: "検索外の選択" }))
          .concat(ids.filter((i) => !D.tracks[i].content_hash).map((i) => ({ id: i, why: "識別待ち" })));
        openEditor(ids.filter((i) => D.tracks[i].content_hash), { batch: true, excluded, originId: ids[0], from: "list" });
        break;
      }
      case "addQueue": {
        const fromMenu = !!closeRowMenu();
        st.dock.manual++;
        const r = D.tracks[id];
        const where = a.dataset.from === "detail" ? "detail" : "row";
        feedback({ at: where, id: where === "row" ? id : undefined, msg: `「${titleOf(r)}」を再生待ちの${st.dock.manual}曲目（自動選曲の前）に追加しました。` });
        if (where === "detail") $("side").querySelector("[data-act=addQueue]")?.focus();
        else if (!fromMenu) $("rows").querySelector(`.r-add[data-id="${id}"]`)?.focus(); else focusRow(id);
        break;
      }
      case "more": st.shown += 100; renderResults(); break;
      case "closePanel": closePanel(); break;
      case "showDock": closePanel(); break;
      case "detailTags": st.panel.tagsOpen = !st.panel.tagsOpen; st.panel.tagQ = ""; render(); break;
      case "techToggle": e.preventDefault(); st.panel.techOpen = !st.panel.techOpen; render(); $("side").querySelector(".tech summary")?.focus(); break;
      case "copyPath": feedback({ at: "tech", msg: "ファイルのパスをコピーしました。" }); $("side").querySelector("[data-act=copyPath]")?.focus(); break;
      case "edit": openEditor([st.panel.id], { originId: st.panel.id }); break;
      case "editYear": openEditor([st.panel.id], { originId: st.panel.id, yearOpen: true }); break;
      case "cancel": cancelEditor(); break;
      case "save": save(st.panel.ses); break;
      case "reload": reload(st.panel.ses); break;
      case "chip": toggleTag(st.panel.ses, k); break;
      case "restore": addTag(st.panel.ses, a.dataset.v); break;
      case "mixAdd": { const s = st.panel.ses; const t = sesTags(s).find((x) => x.key === k); s.draft.add.set(k, t.value); s.draft.remove.delete(k); s.menu = null; render(); $("side").querySelector(`.chip-btn[data-k="${CSS.escape(k)}"]`)?.focus(); break; }
      case "mixRemove": { const s = st.panel.ses; const t = sesTags(s).find((x) => x.key === k); s.draft.remove.set(k, t.value); s.draft.add.delete(k); s.menu = null; render(); $("side").querySelector(`.chip-btn[data-k="${CSS.escape(k)}"]`)?.focus(); break; }
      case "mixKeep": { const s = st.panel.ses; s.draft.add.delete(k); s.draft.remove.delete(k); s.menu = null; render(); $("side").querySelector(`.chip-btn[data-k="${CSS.escape(k)}"]`)?.focus(); break; }
      case "onlyOn": st.panel.ses.onlyChanges = true; render(); break;
      case "onlyOff": st.panel.ses.onlyChanges = false; render(); break;
      case "showAll": st.panel.ses.showAll = true; render(); break;
      case "showLess": st.panel.ses.showAll = false; render(); break;
      case "yearOpen": st.panel.ses.yearOpen = true; render(); ($("side").querySelector("[name=ymode]:checked") || $("side").querySelector("[name=ymode]"))?.focus(); break;
      case "yearClose": st.panel.ses.yearOpen = false; st.panel.ses.yErr = ""; render(); $("side").querySelector("[data-act=yearOpen]")?.focus(); break;
      case "cand": { const s = st.panel.ses; const y = Number(a.dataset.y); s.yErr = ""; setYear(s, { mode: "set", value: y }); announce(`制作年を${y}年に指定する予定にしました。`); break; }
    }
  });
  document.addEventListener("change", (e) => {
    const t = e.target;
    if (t.name === "mode") { st.mode = t.value; feedback({ at: "sheet", msg: `つなぎ方を「${t.value === "all" ? "すべて満たす" : "どれか1つ"}」にしました。${nf(results.length)}曲。` }); $("sheet").querySelector(`[name=mode][value=${t.value}]`)?.focus(); }
    if (t.dataset.act === "unset") { st.yearUnset = t.checked; st.paused.delete("unset"); feedback({ at: "sheet", msg: `${t.checked ? "制作年がない曲に絞りました" : "制作年なしの条件を外しました"}。${nf(results.length)}曲。` }); $("sheet").querySelector("[data-act=unset]")?.focus(); }
    if (t.name === "ymode") {
      const ses = st.panel.ses;
      ses.yErr = "";
      if (t.value === "keep") setYear(ses, null);
      else if (t.value === "set") { const v = Number($("yIn").value); if (Number.isInteger(v) && v >= 1000 && v <= S.NOW_YEAR) setYear(ses, { mode: "set", value: v }); else { render(); $("yIn")?.focus(); } }
      else setYear(ses, { mode: t.value });
      if (t.value !== "set") $("side").querySelector(`[name=ymode][value=${t.value}]`)?.focus();
    }
  });
  document.addEventListener("input", (e) => {
    const t = e.target;
    if (t.id === "tagIn") {
      const ses = st.panel.ses;
      ses.tagQ = t.value; ses.sug = tagSuggestions(ses, t.value); ses.sugActive = defaultTagActive(ses.sug); ses.note = "";
      ses.msg = [...S.clean(t.value)].length > S.MAX_SCALARS ? `タグは${S.MAX_SCALARS}文字までです（いま${[...S.clean(t.value)].length}文字）。` : "";
      const pos = t.selectionStart; render(); const n = $("tagIn"); n.focus(); n.setSelectionRange(pos, pos);
    }
    if (t.id === "detailTagQ") { st.panel.tagQ = t.value; const pos = t.selectionStart; render(); const n = $("detailTagQ"); n.focus(); n.setSelectionRange(pos, pos); }
    if (t.id === "yIn") {
      const ses = st.panel.ses; const v = Number(t.value);
      if (t.value.length === 4) {
        if (Number.isInteger(v) && v >= 1000 && v <= S.NOW_YEAR) { ses.yErr = ""; setYear(ses, { mode: "set", value: v }); }
        else { ses.yErr = v > S.NOW_YEAR ? `未来の年（${v}年）は指定できません。` : "1000〜" + S.NOW_YEAR + " の年を入れてください。"; render(); }
        const n = $("yIn"); n.focus(); n.setSelectionRange(4, 4);
      }
    }
  });
  document.addEventListener("keydown", (e) => {
    const ses = st.panel?.kind === "edit" ? st.panel.ses : null;
    if (e.target.id === "tagIn" && ses) {
      const n = (ses.sug || []).length;
      const act = ses.sugActive ?? -1;
      if (e.key === "ArrowDown" && n) { e.preventDefault(); ses.sugActive = (act + 1) % n; render(); $("tagIn").focus(); return; }
      if (e.key === "ArrowUp" && n) { e.preventDefault(); ses.sugActive = act <= 0 ? n - 1 : act - 1; render(); $("tagIn").focus(); return; }
      if (e.key === "Enter" && !e.isComposing && e.keyCode !== 229 && !(e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        const it = n && act >= 0 ? ses.sug[act] : null;
        if (!it) {
          // Nothing chosen: never turn the typed text into a new tag implicitly. Show the choices again.
          if (!S.clean(e.target.value)) return;
          ses.sug = tagSuggestions(ses, e.target.value); ses.sugActive = n ? -1 : defaultTagActive(ses.sug);
          ses.msg = ""; ses.note = ses.sug.some((x) => x.kind === "lib") ? "候補から選んでください。新しいタグにするときは「新しく作る」を選びます。" : "";
          render(); $("tagIn").focus(); return;
        }
        pickTagOption(ses, act); return;
      }
      if (e.key === "Escape" && n) { e.preventDefault(); ses.sug = []; render(); $("tagIn").focus(); return; }
    }
    if (ses && e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(ses); return; }
    if (e.key === "/" && !/INPUT|TEXTAREA|SELECT/.test(document.activeElement.tagName)) { e.preventDefault(); $("q").focus(); return; }
    if (e.key === "Escape") {
      if (closeRowMenu(true)) return;
      if (ses && ses.menu) { const k = ses.menu; ses.menu = null; render(); $("side").querySelector(`.chip-btn[data-k="${CSS.escape(k)}"]`)?.focus(); return; }
      if (st.sheet) { closeSheet(); return; }
      if (ses) { if (ses.status !== "saving") cancelEditor(); return; }
      if (st.panel) { closePanel(); return; }
      if (st.sel) { st.sel = null; render(); return; }
    }
    // keep Tab inside the full-screen panel when narrow
    if (e.key === "Tab" && st.panel && isNarrow()) {
      const f = [...$("side").querySelectorAll("button:not([disabled]), input:not([disabled]), summary, [tabindex='0']")].filter((x) => x.offsetParent);
      if (!f.length) return;
      if (e.shiftKey && document.activeElement === f[0]) { e.preventDefault(); f[f.length - 1].focus(); }
      else if (!e.shiftKey && document.activeElement === f[f.length - 1]) { e.preventDefault(); f[0].focus(); }
    }
  });
  window.addEventListener("resize", () => { renderSplit(); renderLine(); padSheet(); });
  {
    const sp = $("split");
    let drag = null;
    sp.addEventListener("pointerdown", (e) => { drag = { x: e.clientX, w: clampSide(st.sideW) }; sp.setPointerCapture(e.pointerId); sp.classList.add("is-drag"); e.preventDefault(); });
    sp.addEventListener("pointermove", (e) => { if (drag) setSide(drag.w + (drag.x - e.clientX)); });
    const end = () => { if (!drag) return; drag = null; sp.classList.remove("is-drag"); };
    sp.addEventListener("pointerup", end); sp.addEventListener("pointercancel", end);
    sp.addEventListener("dblclick", () => setSide(SIDE_DEFAULT));
    sp.addEventListener("keydown", (e) => {
      const step = e.shiftKey ? 64 : 16, w = clampSide(st.sideW);
      const next = { ArrowLeft: w + step, ArrowRight: w - step, Home: SIDE_MIN, End: sideMax(), Enter: SIDE_DEFAULT }[e.key];
      if (next === undefined) return;
      e.preventDefault(); setSide(next);
    });
  }

  // Secondary row actions live in the right-click / long-press menu (docs/ui-design.md).
  function openRowMenu(id, x, y) {
    closeRowMenu();
    const r = D.tracks[id];
    const m = document.createElement("div");
    m.className = "menu row-menu"; m.id = "rowMenu"; m.setAttribute("role", "menu"); m.setAttribute("aria-label", `${titleOf(r)} の操作`);
    m.innerHTML = `<button type="button" role="menuitem" data-act="rmEdit" data-id="${id}"${r.content_hash && !S.isReadOnly() ? "" : " disabled"}>タグと年を編集</button>
      <button type="button" role="menuitem" data-act="rmOpen" data-id="${id}">詳細を開く</button>
      <button type="button" role="menuitem" data-act="addQueue" data-id="${id}">再生待ちに追加</button>`;
    document.body.appendChild(m);
    const w = m.offsetWidth, h = m.offsetHeight;
    m.style.left = `${Math.max(8, Math.min(x, window.innerWidth - w - 8))}px`;
    m.style.top = `${Math.max(8, Math.min(y, window.innerHeight - h - 8))}px`;
    m.querySelector("button:not([disabled])").focus();
  }
  function closeRowMenu(refocus) { const m = $("rowMenu"); if (!m) return false; const id = m.querySelector("[data-id]").dataset.id; m.remove(); if (refocus) focusRow(Number(id)); return true; }
  $("rows").addEventListener("contextmenu", (e) => {
    const row = e.target.closest(".row"); if (!row || st.sel) return;
    e.preventDefault();
    const b = row.querySelector(".row-main").getBoundingClientRect();
    openRowMenu(Number(row.dataset.id), e.clientX || b.left + 24, e.clientY || b.bottom - 8);
  });
  $("rows").addEventListener("keydown", (e) => {
    if ((e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && e.target.classList.contains("row-main")) {
      e.preventDefault(); const b = e.target.getBoundingClientRect(); openRowMenu(Number(e.target.dataset.id), b.left + 24, b.bottom - 8);
    }
  });

  // ---------------------------------------------------------------- demo scenarios (?s=)
  const k = (v) => (isYear(v) || v.startsWith("tag:") ? v : `tag:${fold(v)}`);
  const THREE = ["year:2015", k("日本人トラックメーカー"), k("アニソンremix")];
  const typeQ = (v) => { $("q").value = v; $("q").focus(); onInput(); };
  const sesNow = () => st.panel.ses;
  const SCN = {
    base: () => {},
    "type-2015": () => typeQ("2015"),
    "type-pop": () => typeQ("pop"),
    "type-anison": () => { st.keys = ["year:2015", k("日本人トラックメーカー")]; render(); typeQ("アニソン"); },
    "type-similar": () => { st.keys = ["year:2015"]; render(); typeQ("日本人トラックメ"); },
    three: () => { st.keys = [...THREE]; render(); },
    "three-sheet": () => { st.keys = [...THREE]; render(); openSheet(); },
    nine: () => { st.keys = ["year:2015", k("日本人トラックメーカー"), k("アニソンremix"), k("Funkot"), k("Pop"), k("ピークタイム"), k("コール"), k("女性ボーカル"), k("真夜中のテレビ放送が終わったあとにだけ流れる幻のファンコット特集")]; st.mode = "any"; render(); },
    "nine-sheet": () => { SCN.nine(); openSheet(); },
    zero: () => { st.keys = ["year:2014", k("neo rave"), k("日本人トラックメーカー")]; render(); },
    "years-or": () => { st.keys = ["year:2015", "year:2016", k("日本人トラックメーカー"), k("アニソンremix")]; render(); },
    "years-or-sheet": () => { SCN["years-or"](); openSheet(); },
    "paused": () => { SCN["years-or"](); st.paused = new Set(["year:2016", k("アニソンremix")]); render(); openSheet(); },
    "zero-unset": () => { st.keys = ["year:2015", k("日本人トラックメーカー")]; st.yearUnset = true; render(); },
    "wide-detail": () => { SCN.detail(); setSide(560); },
    "queued-row": () => { SCN.three(); $("rows").querySelector(".r-add").click(); },
    "queued-detail": () => { SCN.detail(); $("side").querySelector("[data-act=addQueue]").click(); },
    "edit-new-tag": () => { SCN.detail(); openEditor([F.signalMp3.id], { originId: F.signalMp3.id }); const i = $("tagIn"); i.value = "コーラス隊"; i.dispatchEvent(new Event("input", { bubbles: true })); },
    unset: () => { st.yearUnset = true; st.keys = [k("Funkot")]; render(); openSheet(); },
    detail: () => { st.keys = [...THREE]; render(); openDetail(F.signalMp3.id); },
    "detail-flac": () => { st.keys = [...THREE]; render(); openDetail(F.signalFlac.id); },
    "detail-tech": () => { st.keys = [...THREE]; render(); openDetail(F.signalMp3.id); st.panel.techOpen = true; render(); },
    "detail-copy": () => { st.keys = [...THREE]; render(); openDetail(F.copyA.id); st.panel.techOpen = true; render(); },
    "detail-many": () => { openDetail(F.huge.id); },
    "detail-many-all": () => { openDetail(F.huge.id); st.panel.tagsOpen = true; render(); },
    "detail-bare": () => { openDetail(F.bare.id); },
    "detail-long": () => { st.keys = [...THREE]; render(); openDetail(F.longTitle.id); },
    "detail-conflict": () => { openDetail(F.conflict.id); },
    "detail-pending": () => { openDetail(F.pending.id); },
    edit: () => { SCN.detail(); openEditor([F.signalMp3.id], { originId: F.signalMp3.id }); const s = sesNow(); s.draft.add.set(k("コール"), "コール"); s.draft.remove.set(k("Pop"), "Pop"); render(); },
    "edit-typing": () => { SCN.detail(); openEditor([F.signalMp3.id], { originId: F.signalMp3.id }); const i = $("tagIn"); i.value = "コー"; i.dispatchEvent(new Event("input", { bubbles: true })); },
    "edit-year": () => { openDetail(F.conflict.id); openEditor([F.conflict.id], { originId: F.conflict.id, yearOpen: true }); },
    "edit-many": () => { openDetail(F.huge.id); openEditor([F.huge.id], { originId: F.huge.id }); const s = sesNow(); const t = sesTags(s)[5]; s.draft.remove.set(t.key, t.value); s.draft.add.set(k("練習用"), "練習用"); render(); },
    "edit-many-find": () => { SCN["edit-many"](); const i = $("tagIn"); i.value = "Retro"; i.dispatchEvent(new Event("input", { bubbles: true })); sesNow().sug = []; render(); },
    batch: () => { st.keys = [...THREE]; render(); st.sel = new Set([F.signalMp3.id, F.signalFlac.id, F.copyA.id, F.copyB.id, F.noId.id]); render(); document.querySelector("[data-act=batch]").click(); },
    "batch-menu": () => { SCN.batch(); toggleTag(sesNow(), k("Pop")); },
    "batch-changes": () => { SCN.batch(); const s = sesNow(); s.draft.add.set(k("Pop"), "Pop"); s.draft.add.set(k("コール"), "コール"); const t = sesTags(s).find((x) => x.key === k("アニソンremix")); s.draft.remove.set(t.key, t.value); render(); },
    fail: () => { SCN.edit(); S.setNext("persist_failed"); return save(sesNow()); },
    busy: () => { SCN.edit(); S.setNext("busy"); return save(sesNow()); },
    stale: () => { SCN.edit(); S.setNext("stale_revision"); return save(sesNow()); },
    "stale-reloaded": async () => { await SCN.stale(); reload(sesNow()); },
    identity: () => { SCN.edit(); S.setNext("identity_changed"); return save(sesNow()); },
    readonly: () => { SCN.edit(); S.setNext("store_read_only"); return save(sesNow()); },
    saved: async () => { SCN.edit(); await save(sesNow()); },
    "saved-out": async () => { SCN.detail(); openEditor([F.signalMp3.id], { originId: F.signalMp3.id }); sesNow().draft.remove.set(k("アニソンremix"), "アニソンremix"); render(); await save(sesNow()); },
    "noop": async () => { SCN.batch(); const s = sesNow(); s.draft.remove.set(k("要確認"), "要確認"); render(); await save(sesNow()); },
  };
  window.__scn = SCN; window.__st = st; window.__results = () => results; window.__count = (f) => count({ text: "", keys: [], mode: "all", yearUnset: false, ...f });
  window.__idx = () => ({ keysByRow, unsetOk, labelByKey, countByKey });

  const sel = $("demoScn");
  sel.innerHTML = Object.keys(SCN).map((s) => `<option value="${s}">${s}</option>`).join("");
  sel.addEventListener("change", () => { location.search = `?s=${sel.value}${new URLSearchParams(location.search).get("theme") ? `&theme=${new URLSearchParams(location.search).get("theme")}` : ""}`; });
  $("demoNext").addEventListener("change", (e) => S.setNext(e.target.value));
  $("demoToggle").addEventListener("click", () => { const o = $("demo").classList.toggle("is-open"); $("demoToggle").setAttribute("aria-expanded", String(o)); });

  // ---------------------------------------------------------------- boot
  rebuildIndex();
  const params = new URLSearchParams(location.search);
  if (params.get("theme")) document.documentElement.dataset.theme = params.get("theme");
  if (params.get("fast")) window.__fast = true;
  render();
  const scn = params.get("s");
  if (scn && SCN[scn]) { sel.value = scn; window.__ready = Promise.resolve(SCN[scn]()).then(() => (window.__done = true)); }
  else { window.__ready = Promise.resolve(); window.__done = true; }
})();

// Overprint Two-Plate (#198 agy) — Interactive Prototype
// Preserves Claude's Overprint Liner non-target shell; reimagines Search (A),
// Detail (B), and Tag Editing (C) around the unified 2-kind model (year + tag).
(function () {
  "use strict";

  const FK = window.FK;
  const { songs, playlists } = FK;
  const $ = (sel, root = document) => root.querySelector(sel);
  const app = $("#app");
  const esc = (s) =>
    String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  const fmtN = (n) => n.toLocaleString("ja-JP");
  const fmtDur = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  const INK = { blue: "var(--blue)", teal: "var(--teal)", orange: "var(--orange)", violet: "var(--violet)", pink: "var(--pink-text)" };
  const KIND_PLATE = { year: "年", tag: "タグ", text: "文字" };
  const KIND_LABEL = { year: "制作年", tag: "タグ", text: "曲名・アーティスト" };
  const SEMANTIC_LABEL = { recording: "録音日", generic: "日付・年", release: "発売日", original: "元の発売日" };
  const ORIGIN_LABEL = { embedded: "埋め込みメタデータ", manual: "手動追加", both: "両方（埋め込み＋手動）" };

  const ICON = {
    plus: '<svg viewBox="0 0 24 24"><path d="M11 4h2v7h7v2h-7v7h-2v-7H4v-2h7z"/></svg>',
    check: '<svg viewBox="0 0 24 24"><path d="m9.5 16.2-4.2-4.2-1.4 1.4 5.6 5.6L21 7.4 19.6 6z"/></svg>',
    x: '<svg viewBox="0 0 24 24"><path d="M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12l5.6 5.6-1.4 1.4-5.6-5.6L6.4 19 5 17.6 10.6 12 5 6.4z"/></svg>',
    heart: '<svg viewBox="0 0 24 24"><path d="M12 20.3 4.6 13A4.8 4.8 0 0 1 12 6.6 4.8 4.8 0 0 1 19.4 13z"/></svg>',
    heartO: '<svg viewBox="0 0 24 24"><path d="M12 20.3 4.6 13A4.8 4.8 0 0 1 12 6.6 4.8 4.8 0 0 1 19.4 13zm0-2.8 6-5.9a2.8 2.8 0 0 0-4.6-3.3L12 9.8l-1.4-1.5a2.8 2.8 0 0 0-4.6 3.3z"/></svg>',
    chev: '<svg viewBox="0 0 24 24"><path d="m7 9.5 5 5 5-5 1.4 1.4-6.4 6.4-6.4-6.4z"/></svg>',
    back: '<svg viewBox="0 0 24 24"><path d="m10 5.6 1.4 1.4-4 4H20v2H7.4l4 4L10 18.4 3.6 12z"/></svg>',
    trash: '<svg viewBox="0 0 24 24"><path d="M9 3h6l1 2h4v2H4V5h4zm-3 6h12l-1 12H7z"/></svg>',
    select: '<svg viewBox="0 0 24 24"><path d="M4 4h7v7H4zm2 2v3h3V6zm7 0h8v2h-8zm0 9h8v2h-8zM4 13h7v7H4zm1.6 3.4 1.4-1.4 1 1 2.4-2.4 1.4 1.4-3.8 3.8z"/></svg>',
    pause: '<svg viewBox="0 0 24 24"><path d="M7 5h4v14H7zm6 0h4v14h-4z"/></svg>',
    next: '<svg viewBox="0 0 24 24"><path d="M6 5.5 15 12l-9 6.5zM16 5h2v14h-2z"/></svg>',
    tag: '<svg viewBox="0 0 24 24"><path d="M3 4h9l9 9-8 8-9-9V4zm4 2.5A1.5 1.5 0 1 0 7 9.5a1.5 1.5 0 0 0 0-3z"/></svg>',
    list: '<svg viewBox="0 0 24 24"><path d="M4 6h12v2H4zm0 5h12v2H4zm0 5h8v2H4zm13-2v-3h2v3h3v2h-3v3h-2v-3h-3v-2z"/></svg>',
  };

  // ---- Service & Snapshot -------------------------------------------------
  const tagService = new FK.MockTagService();
  let snapshot = tagService.listTrackTags();
  let tagIndex = FK.buildTagIndex(songs, snapshot);

  function refreshSnapshot() {
    snapshot = tagService.listTrackTags();
    tagIndex = FK.buildTagIndex(songs, snapshot);
  }

  function trackState(song) {
    return snapshot.tracks[song.path] || null;
  }
  function trackYear(song) {
    const st = trackState(song);
    const y = st?.effective.find((t) => t.kind === "year");
    return y ? Number(y.value) : null;
  }
  function trackTags(song) {
    const st = trackState(song);
    return st ? st.effective.filter((t) => t.kind === "tag") : [];
  }

  // ---- App State ----------------------------------------------------------
  let uid = 1;
  const S = {
    clauses: [], // { id, kind: "year" | "tag" | "text", key, value, on: true }
    mode: "all", // "all" | "any"
    yearUnset: false,
    input: "",
    lens: false,
    lensMode: "browse", // "browse" | "manage"
    sugIndex: 0,
    suggLimit: 10,
    dest: "queue",
    sim: "ok", // "ok" | "loading" | "error"
    sort: "added",
    limit: 60,
    selectMode: false,
    selected: new Set(),
    open: null, // track id open in Detail Drawer
    active: null,
    detailTechOpen: false,
    detailTagFilter: "",
    detailTagsExpanded: false,
    dockOpen: false,
    destList: false,
    rbMenu: false,
    lastAdded: null,
    undoStack: [],
    after: null,
  };

  const L = { queue: [], fri: [], work: [], anison: [], fav: [] };
  const byId = new Map(songs.map((s) => [s.id, s]));
  const pickIds = (n, off) => Array.from({ length: n }, (_, i) => songs[(off + i * 131) % songs.length].id);
  pickIds(4, 40).forEach((id) => L.queue.push({ id, auto: false }));
  pickIds(3, 900).forEach((id) => L.queue.push({ id, auto: true }));
  pickIds(23, 1200).forEach((id) => L.fri.push({ id }));
  pickIds(61, 5000).forEach((id) => L.work.push({ id }));
  pickIds(11, 7000).forEach((id) => L.anison.push({ id }));
  pickIds(140, 3000).forEach((id) => L.fav.push({ id }));

  const nowPlaying = songs[3]; // 星屑ラジオ体操第二 or another track
  const twinKey = (s) => `${s.title}\u0000${s.artist}`;
  const twinGroups = new Map();
  for (const s of songs) {
    const k = twinKey(s);
    if (!twinGroups.has(k)) twinGroups.set(k, []);
    twinGroups.get(k).push(s);
  }
  const byHashGroups = new Map();
  for (const s of songs) {
    if (!s.content_hash) continue;
    if (!byHashGroups.has(s.content_hash)) byHashGroups.set(s.content_hash, []);
    byHashGroups.get(s.content_hash).push(s);
  }

  let suppressFocusOpen = false;
  const isNarrow = () => window.innerWidth <= 760;

  // ---- Filtering (exact src/lib/tag-filter.ts + Library.svelte) ----------
  const foldSearch = (s) =>
    String(s ?? "")
      .normalize("NFKC")
      .toLowerCase()
      .replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60))
      .replace(/りみっくす/g, "remix")
      .replace(/anison[g]?/g, "あにそん")
      .replace(/nihonjin/g, "日本人")
      .replace(/[\s・:：\-_/()（）]/g, "");

  function matchesTextQuery(song, query) {
    const fq = foldSearch(query);
    if (!fq) return true;
    return foldSearch(song.title).includes(fq) || foldSearch(song.artist).includes(fq);
  }

  function filterWith(clauses, mode = S.mode, yearUnset = S.yearUnset) {
    const active = clauses.filter((c) => c.on);
    const tagKeys = active.filter((c) => c.kind !== "text").map((c) => c.key);
    const textClauses = active.filter((c) => c.kind === "text");
    if (!tagKeys.length && !yearUnset && !textClauses.length) return songs;

    return songs.filter((song) => {
      for (const tc of textClauses) {
        if (!matchesTextQuery(song, tc.value)) return false;
      }
      if (tagKeys.length || yearUnset) {
        return FK.matchesTagFilter(tagIndex, song.path, { keys: tagKeys, mode, yearUnset });
      }
      return true;
    });
  }

  const SORTS = {
    added: ["新しく追加した順", (a, b) => b.added - a.added],
    title: ["曲名順", (a, b) => a.title.localeCompare(b.title, "ja")],
    artist: ["アーティスト順", (a, b) => (a.artist || "").localeCompare(b.artist || "", "ja")],
    year: ["制作年が新しい順", (a, b) => (trackYear(b) || 0) - (trackYear(a) || 0)],
    plays: ["よく聴いた順", (a, b) => b.plays - a.plays],
  };

  let result = songs;
  let lastGood = songs;
  let sugg = { out: [], total: 0, more: 0, isAmbiguousYear: false };

  function compute() {
    sugg = S.lens && S.lensMode === "browse" && S.input.trim() ? computeSuggestions() : { out: [], total: 0, more: 0, isAmbiguousYear: false };
    if (S.sugIndex >= sugg.out.length) S.sugIndex = 0;
    result = filterWith(S.clauses, S.mode, S.yearUnset).slice().sort(SORTS[S.sort][1]);
    if (S.sim === "ok") lastGood = result;
  }

  // ---- Candidate Suggestions (strictly 2 kinds + text) --------------------
  function previewAddCount(cand) {
    const fake = { id: -1, kind: cand.kind, key: cand.key, value: cand.value, on: true };
    const nextClauses = [...S.clauses, fake];
    return filterWith(nextClauses, S.mode, S.yearUnset).length;
  }

  function computeSuggestions() {
    const q = S.input.trim();
    const out = [];
    if (!q) return { out, total: 0, more: 0, isAmbiguousYear: false };

    const fq = foldSearch(q);
    const activeKeys = new Set(S.clauses.map((c) => c.key));
    const isFourDigits = /^\d{4}$/.test(q);

    // Match against unified 2-kind candidates (year + tag)
    const matchedCands = [];
    for (const c of tagIndex.candidates) {
      const fVal = foldSearch(c.value);
      const pos = fVal.indexOf(fq);
      if (pos < 0) continue;
      let score = 0;
      if (c.value.toLowerCase() === q.toLowerCase()) score += 100;
      else if (fVal === fq) score += 80;
      else if (pos === 0) score += 30;
      else score += 5;
      if (isFourDigits && c.kind === "year" && c.value === q) score += 15;
      if (isFourDigits && c.kind === "tag" && c.value === q) score += 10;
      matchedCands.push({ cand: c, score });
    }

    matchedCands.sort((a, b) => b.score - a.score || b.cand.count - a.cand.count);

    const hasExactYear = isFourDigits && matchedCands.some((x) => x.cand.kind === "year" && x.cand.value === q);
    const hasExactTag = isFourDigits && matchedCands.some((x) => x.cand.kind === "tag" && x.cand.value === q);
    const isAmbiguousYear = isFourDigits && hasExactYear && hasExactTag;

    const shownCands = matchedCands.slice(0, S.suggLimit);
    for (const { cand } of shownCands) {
      out.push({
        kind: cand.kind,
        key: cand.key,
        value: cand.value,
        libCount: cand.count,
        nextCount: previewAddCount(cand),
        picked: activeKeys.has(cand.key),
      });
    }

    // Text search option: always offer title/artist search
    const textCand = { kind: "text", key: `text:${q}`, value: q };
    const textItem = {
      kind: "text",
      key: textCand.key,
      value: q,
      libCount: songs.filter((s) => matchesTextQuery(s, q)).length,
      nextCount: previewAddCount(textCand),
      picked: activeKeys.has(textCand.key),
    };

    // Place text option cleanly right after exact matches (3rd on 2015, or 1st if no exact tag starts with q)
    const insertAt = isAmbiguousYear ? Math.min(2, out.length) : matchedCands[0]?.score >= 30 ? Math.min(2, out.length) : 0;
    out.splice(insertAt, 0, textItem);

    const more = Math.max(0, matchedCands.length - shownCands.length);
    return { out, total: matchedCands.length, more, isAmbiguousYear };
  }

  // ---- Clause Mutations ---------------------------------------------------
  function pushUndo(label) {
    S.undoStack.push({
      label,
      clauses: JSON.parse(JSON.stringify(S.clauses)),
      mode: S.mode,
      yearUnset: S.yearUnset,
    });
    if (S.undoStack.length > 10) S.undoStack.shift();
  }

  function undoQuery() {
    const prev = S.undoStack.pop();
    if (!prev) return;
    S.clauses = prev.clauses;
    S.mode = prev.mode;
    S.yearUnset = prev.yearUnset;
    update();
  }

  function addCondition(kind, key, value, opts = {}) {
    if (S.clauses.some((c) => c.key === key)) {
      if (opts.toggleIfPresent) {
        removeClauseByKey(key, opts.silent);
      } else {
        S.input = "";
        S.sugIndex = 0;
        render();
      }
      return;
    }
    pushUndo(`${value}を追加前`);
    S.clauses.push({ id: uid++, kind, key, value, on: true });
    S.input = "";
    S.sugIndex = 0;
    S.suggLimit = 10;
    update();
  }

  function removeClause(id, silent = false) {
    const idx = S.clauses.findIndex((c) => c.id === id);
    if (idx < 0) return;
    const removed = S.clauses[idx];
    pushUndo(`条件「${clauseDisplay(removed)}」を削除前`);
    S.clauses.splice(idx, 1);
    update();
    if (!silent) {
      toast(`条件「${clauseDisplay(removed)}」を外しました`, "元に戻す", () => undoQuery());
    }
  }

  function removeClauseByKey(key, silent = false) {
    const c = S.clauses.find((x) => x.key === key);
    if (c) removeClause(c.id, silent);
  }

  function clearAllConditions() {
    if (!S.clauses.length && !S.yearUnset) return;
    pushUndo("全解除前");
    S.clauses = [];
    S.yearUnset = false;
    S.mode = "all";
    update();
    toast("検索条件をすべて外しました", "元に戻す", () => undoQuery());
  }

  function clauseDisplay(c) {
    if (c.kind === "year") return `${c.value}年`;
    if (c.kind === "tag" && /^\d{4}$/.test(c.value)) return `タグ「${c.value}」`;
    if (c.kind === "text") return `「${c.value}」`;
    return c.value;
  }

  function addTo(destId, ids, fromEl) {
    const d = playlists.find((p) => p.id === destId);
    const list = L[destId];
    const validIds = ids.filter((id) => {
      const s = byId.get(id);
      return s && !s.missing && s.funkot;
    });
    if (!validIds.length) {
      toast("ファイルが見つからない、または対象外の曲は追加できません");
      return;
    }
    if (d.kind === "fav") {
      const has = new Set(list.map((x) => x.id));
      const fresh = validIds.filter((id) => !has.has(id));
      if (validIds.length === 1 && has.has(validIds[0])) {
        const at = list.findIndex((x) => x.id === validIds[0]);
        const [removed] = list.splice(at, 1);
        render();
        toast(`「${byId.get(validIds[0]).title}」をお気に入りから外しました`, "元に戻す", () => {
          list.splice(at, 0, removed);
          render();
        });
        return;
      }
      fresh.forEach((id) => list.push({ id, fresh: true }));
      fly(fromEl);
      render();
      toast(
        fresh.length === 1
          ? `「${byId.get(fresh[0]).title}」をお気に入りに登録しました`
          : `${fresh.length}曲をお気に入りに登録しました`
      );
      return;
    }
    list.forEach((x) => (x.fresh = false));
    let at = list.length;
    if (destId === "queue") {
      at = list.findIndex((x) => x.auto);
      if (at < 0) at = list.length;
    }
    const items = validIds.map((id) => ({ id, auto: false, fresh: true }));
    list.splice(at, 0, ...items);
    const pos = at + 1;
    S.lastAdded = validIds.length === 1 ? { id: validIds[0], dest: destId, pos } : null;
    fly(fromEl);
    render();
    toast(
      validIds.length === 1
        ? `「${byId.get(validIds[0]).title}」を${d.name}の${pos}番目に追加しました`
        : `${validIds.length}曲を${d.name}の${pos}番目から追加しました`,
      "取り消す",
      () => {
        list.splice(at, items.length);
        S.lastAdded = null;
        render();
      }
    );
  }

  // ---- Render: Query Summary (#summary) ----------------------------------
  function termHTML(c) {
    const plate = KIND_PLATE[c.kind];
    const label = clauseDisplay(c);
    const statusText = c.on ? "" : "（一時停止中）";
    const rmBtn = `<button class="term-rm" type="button" data-act="rm-clause" data-id="${c.id}" aria-label="条件「${esc(label)}」を外す" title="外す">${ICON.x}</button>`;
    return `<span class="term-wrap" data-id="${c.id}">
      <button class="term${c.on ? "" : " is-off"}" type="button" data-kind="${c.kind}" data-act="open-manage" aria-label="${esc(KIND_LABEL[c.kind])} ${esc(label)}${statusText}。条件を整理">${`<span class="t-plate" data-kind="${c.kind}" aria-hidden="true">${plate}</span>`}<span class="t-label">${esc(label)}</span></button>${rmBtn}
    </span>`;
  }

  function renderQuery() {
    const st = $("#status");
    st.className = "status";
    if (S.sim === "loading") st.innerHTML = `<span>${fmtN(songs.length)}曲を照合しています…</span>`;
    else if (S.sim === "error") {
      st.className = "status is-error";
      st.innerHTML = `<span>タグを読み込めませんでした。下は前回の検索結果です。</span><button type="button" data-act="retry">再試行</button>`;
    } else {
      st.innerHTML = "";
    }
    st.hidden = !st.innerHTML;

    const box = $("#summary");
    const totalConds = S.clauses.length + (S.yearUnset ? 1 : 0);
    if (!totalConds) {
      box.hidden = true;
      box.innerHTML = "";
    } else {
      box.hidden = false;
      const join = S.mode === "all" ? "かつ" : "または";
      const parts = S.clauses.map((c, i) => (i ? `<span class="t-join" aria-hidden="true">${c.kind === "text" && S.mode === "any" ? "かつ" : join}</span>` : "") + termHTML(c));
      if (S.yearUnset) {
        const sep = S.clauses.length ? `<span class="t-join is-fixed" aria-hidden="true">かつ</span>` : "";
        parts.push(
          `${sep}<span class="term-wrap" data-unset="1"><button class="term" type="button" data-kind="year" data-act="open-manage" aria-label="制作年が未設定（常にAND）。条件を整理"><span class="t-plate" data-kind="year" aria-hidden="true">年</span><span class="t-label">年未設定</span></button><button class="term-rm" type="button" data-act="toggle-unset" aria-label="「制作年が未設定」を外す" title="外す">${ICON.x}</button></span>`
        );
      }
      const paused = S.clauses.filter((c) => !c.on).length;
      const showManage = totalConds >= 2 || paused > 0;
      box.innerHTML = `<div class="terms" id="terms">${parts.join("")}</div>
        ${showManage ? `<button class="sum-edit" type="button" data-act="open-manage" aria-label="条件を整理（${totalConds}件${paused ? `、うち${paused}件一時停止中` : ""}）">条件を整理</button>` : ""}
        <button class="sum-clear icon-btn" type="button" data-act="clear-all" aria-label="条件をすべて外す" title="条件をすべて外す">${ICON.x}</button>`;
      fitTerms($("#terms"), paused);
    }

    const fi = $("#finderInput");
    if (document.activeElement !== fi) fi.value = S.input;
    fi.setAttribute("aria-expanded", String(S.lens));
  }

  function fitTerms(box, pausedCount) {
    if (!box || box.scrollWidth <= box.clientWidth + 1) return;
    const items = [...box.children];
    let hiddenCount = 0;
    const more = document.createElement("button");
    more.type = "button";
    more.className = "t-more";
    more.dataset.act = "open-manage";
    box.appendChild(more);
    while (box.scrollWidth > box.clientWidth + 1 && items.length > 1) {
      const el = items.pop();
      el.hidden = true;
      if (el.classList.contains("term-wrap")) hiddenCount += 1;
      more.textContent = pausedCount ? `ほか${hiddenCount}件（休止${pausedCount}）` : `ほか${hiddenCount}件`;
      more.setAttribute("aria-label", `隠れている${hiddenCount}件の条件を表示して整理`);
    }
    const vis = items.filter((e) => !e.hidden);
    if (vis.length && vis[vis.length - 1].classList.contains("t-join")) {
      vis[vis.length - 1].hidden = true;
    }
  }

  // ---- Render: Search Palette & Condition Organizer (#lens) ---------------
  function ensureLensShell() {
    const el = $("#lens");
    if (el.querySelector(".lens-body")) return;
    el.innerHTML = `
      <div class="lens-head">
        <button class="icon-btn" type="button" data-act="close-lens" aria-label="検索を閉じる">${ICON.back}</button>
        <label class="finder-field">
          <input id="lensInput" type="search" autocomplete="off" spellcheck="false"
            placeholder="曲名・アーティスト・タグ・制作年で探す" aria-label="曲名・アーティスト・タグ・制作年で探す" aria-controls="suggList">
        </label>
      </div>
      <div class="lens-body" id="lensBody"></div>
      <div class="lens-foot" id="lensFoot"></div>
    `;
    const li = $("#lensInput");
    li.addEventListener("input", onSearchInput);
    li.addEventListener("keydown", onSearchKeydown);
  }

  function renderLens() {
    const el = $("#lens");
    el.hidden = !S.lens;
    if (!S.lens) return;
    ensureLensShell();

    const li = $("#lensInput");
    if (document.activeElement !== li) li.value = S.input;

    const body = $("#lensBody");
    const foot = $("#lensFoot");

    if (S.lensMode === "manage") {
      body.innerHTML = renderOrganizerHTML();
      const paused = S.clauses.filter((c) => !c.on).length;
      const totalConds = S.clauses.length + (S.yearUnset ? 1 : 0);
      foot.innerHTML = `
        <span class="lens-foot-note">Esc で閉じる</span>
        ${paused ? `<button class="btn" type="button" data-act="resume-all">すべて再開 (${paused})</button>` : ""}
        ${S.undoStack.length ? `<button class="btn" type="button" data-act="undo-query">元に戻す</button>` : ""}
        <button class="btn" type="button" data-act="clear-all" ${totalConds ? "" : "disabled"}>全解除</button>
        <button class="btn primary" type="button" data-act="close-lens">${S.sim === "loading" ? "照合中…" : `${fmtN(result.length)}曲を表示`}</button>
      `;
      return;
    }

    // Browse / Typing mode (ZERO kind tabs, ZERO advanced logic buttons!)
    if (S.sim === "error") {
      body.innerHTML = `<section><h2>候補を読み込めませんでした</h2><p class="lens-empty">タグ索引を読めないため候補を出せません。</p><div><button class="btn" type="button" data-act="retry">再試行</button></div></section>`;
    } else if (S.input.trim()) {
      body.innerHTML = renderTypingSuggestionsHTML();
    } else {
      body.innerHTML = renderQuickPickerHTML();
    }

    const totalConds = S.clauses.length + (S.yearUnset ? 1 : 0);
    foot.innerHTML = `
      <span class="lens-foot-note">候補を押すと即座に絞り込まれます · Esc で閉じる</span>
      ${totalConds >= 2 ? `<button class="btn" type="button" data-act="open-manage">条件を整理 (${totalConds})</button>` : ""}
      <button class="btn primary" type="button" data-act="close-lens">${S.sim === "loading" ? "照合中…" : `${fmtN(result.length)}曲を表示`}</button>
    `;
  }

  function hl(text) {
    const q = S.input.trim();
    if (!q) return esc(text);
    const i = text.toLowerCase().indexOf(q.toLowerCase());
    if (i < 0) return esc(text);
    return esc(text.slice(0, i)) + "<mark>" + esc(text.slice(i, i + q.length)) + "</mark>" + esc(text.slice(i + q.length));
  }

  function renderTypingSuggestionsHTML() {
    const { out, total, more, isAmbiguousYear } = sugg;
    const hasActive = S.clauses.length > 0 || S.yearUnset;
    const rows = out
      .map((o, i) => {
        const dead = o.nextCount === 0;
        const nameText =
          o.kind === "year"
            ? `制作年 ${esc(o.value)}`
            : o.kind === "tag" && /^\d{4}$/.test(o.value)
            ? `タグ「${hl(o.value)}」`
            : o.kind === "text"
            ? `「${esc(o.value)}」を曲名・アーティストに含む`
            : hl(o.value);
        const subText =
          o.kind === "year"
            ? `曲の制作年が ${o.value} 年（ライブラリ ${fmtN(o.libCount)}曲）`
            : o.kind === "tag" && /^\d{4}$/.test(o.value)
            ? `名前が「${o.value}」のタグ（制作年とは別条件・ライブラリ ${fmtN(o.libCount)}曲）`
            : o.kind === "text"
            ? `文字検索（ライブラリ ${fmtN(o.libCount)}曲）`
            : `タグ（ライブラリ ${fmtN(o.libCount)}曲）`;
        const rightCount = o.picked
          ? `<b>選択中</b>`
          : hasActive
          ? `追加すると <b>${fmtN(o.nextCount)}</b>曲`
          : `<b>${fmtN(o.libCount)}</b>曲`;
        return `<li class="sugg${dead ? " is-dead" : ""}${o.picked ? " is-picked" : ""}" role="option" id="sg${i}" aria-selected="${i === S.sugIndex}" data-act="pick-sugg" data-kind="${o.kind}" data-key="${esc(o.key)}" data-val="${esc(o.value)}">
          <span class="t-plate" data-kind="${o.kind}" aria-hidden="true">${KIND_PLATE[o.kind]}</span>
          <span class="sugg-main"><span class="sugg-name">${nameText}</span><span class="sugg-sub">${subText}</span></span>
          <span class="sugg-n">${rightCount}</span>
        </li>`;
      })
      .join("");

    return `<section>
      <h2>候補 <span class="aside">${total ? `${fmtN(total)}件のタグ・年が一致` : "文字検索で探せます"}</span></h2>
      ${isAmbiguousYear ? `<div class="disambig-note" role="note">「${esc(S.input.trim())}」は「制作年」と「タグ」の2種類があります。探したい方を選んでください。</div>` : ""}
      <ul class="sugg-list" role="listbox" id="suggList" aria-label="検索候補">${rows}</ul>
      ${more ? `<div><button class="btn small" type="button" data-act="more-sugg">さらに候補を表示（残り ${fmtN(more)}件）</button></div>` : ""}
    </section>`;
  }

  function renderQuickPickerHTML() {
    // Year bars built from non-year conditions so users can inspect year distribution
    const nonYearClauses = S.clauses.filter((c) => c.on && c.kind !== "year");
    const yearBase = filterWith(nonYearClauses, S.mode, false);
    const yearCounts = new Map();
    let unsetCount = 0;
    for (const s of yearBase) {
      const y = trackYear(s);
      if (y) yearCounts.set(y, (yearCounts.get(y) || 0) + 1);
      else {
        const st = trackState(s);
        if (st && (st.manual.year.mode === "unset" || st.metadata_status !== "pending")) unsetCount += 1;
      }
    }
    const maxY = Math.max(1, ...yearCounts.values());
    const activeYears = new Set(S.clauses.filter((c) => c.kind === "year" && c.on).map((c) => c.value));
    let bars = "";
    for (let y = 2008; y <= 2026; y++) {
      const n = yearCounts.get(y) || 0;
      const on = activeYears.has(String(y));
      bars += `<button class="year-bar" type="button" data-act="pick-year" data-val="${y}" aria-pressed="${on}" aria-label="制作年 ${y}年 ${fmtN(n)}曲"><i style="height:${Math.max(3, (n / maxY) * 62)}px"></i><span>${String(y).slice(2)}</span></button>`;
    }

    // Unified flat tag list (NO genre/custom split!)
    const activeTagKeys = new Set(S.clauses.filter((c) => c.kind === "tag").map((c) => c.key));
    const topTags = tagIndex.candidates
      .filter((c) => c.kind === "tag")
      .slice()
      .sort((a, b) => b.count - a.count)
      .slice(0, 12);

    const tagChips = topTags
      .map((c) => {
        const on = activeTagKeys.has(c.key);
        return `<button class="chip" type="button" data-act="pick-tag" data-key="${esc(c.key)}" data-val="${esc(c.value)}" aria-pressed="${on}" aria-label="タグ ${esc(c.value)} ${fmtN(c.count)}曲"><span>${esc(c.value)}</span><span class="n">${fmtN(c.count)}</span></button>`;
      })
      .join("");

    const recentSection =
      !S.clauses.length && !S.yearUnset
        ? `<section>
            <h2>よく使う組み合わせ</h2>
            <div class="recent">
              <button type="button" data-act="preset-3and">
                <span class="r-terms">制作年 2015年 ＋ 日本人トラックメーカー ＋ アニソンremix</span>
                <span class="r-n">すぐ試す</span>
              </button>
              <button type="button" data-act="preset-pop">
                <span class="r-terms">Pop ＋ 2019年</span>
                <span class="r-n">すぐ試す</span>
              </button>
            </div>
          </section>`
        : "";

    return `
      <section>
        <div class="year-head-row">
          <h2>制作年 <span class="aside">1曲につき1つ</span></h2>
          <button class="unset-pill" type="button" data-act="toggle-unset" aria-pressed="${S.yearUnset}">制作年が未設定 (${fmtN(unsetCount)}曲)</button>
        </div>
        <div class="years" role="group" aria-label="制作年グラフ">${bars}</div>
      </section>
      <section>
        <h2>タグ <span class="aside">全${fmtN(tagIndex.candidates.filter((c) => c.kind === "tag").length)}件・入力で絞り込み</span></h2>
        <div class="chips">${tagChips}</div>
      </section>
      ${recentSection}
    `;
  }

  function renderOrganizerHTML() {
    const activeNonText = S.clauses.filter((c) => c.on && c.kind !== "text");
    const yearKeys = activeNonText.filter((c) => c.kind === "year").map((c) => c.key);
    const hasContradiction = FK.hasYearAndConflict(
      activeNonText.map((c) => c.key),
      S.mode,
      S.yearUnset
    );
    const anyWithUnsetWarning = S.mode === "any" && S.yearUnset && yearKeys.length > 0 && !hasContradiction;

    const allCount = filterWith(S.clauses, "all", S.yearUnset).length;
    const anyCount = filterWith(S.clauses, "any", S.yearUnset).length;

    const activeDesc = [];
    for (const c of S.clauses) {
      if (!c.on) continue;
      activeDesc.push(clauseDisplay(c));
    }
    if (S.yearUnset) activeDesc.push("制作年が未設定");

    const sentence = activeDesc.length
      ? `${esc(activeDesc.join(S.mode === "all" ? " かつ " : " または "))} → <strong>${fmtN(result.length)}曲</strong>`
      : `条件がすべて一時停止中（全 ${fmtN(songs.length)}曲）`;

    const rowsHTML = S.clauses
      .map((c, idx) => {
        const joinText = idx === 0 ? "条件" : c.kind === "text" && S.mode === "any" ? "かつ(文字)" : S.mode === "all" ? "かつ" : "または";
        const singleCount = filterWith([{ ...c, on: true }], "all", false).length;
        return `<li class="ledger-row${c.on ? "" : " is-off"}" data-id="${c.id}">
          <span class="ledger-join">${joinText}</span>
          <span class="t-plate" data-kind="${c.kind}">${KIND_PLATE[c.kind]}</span>
          <span class="ledger-val">${esc(clauseDisplay(c))}</span>
          <span class="ledger-n">${fmtN(singleCount)}曲</span>
          <button class="switch" type="button" role="switch" data-act="toggle-clause" data-id="${c.id}" aria-checked="${c.on}" aria-label="条件「${esc(clauseDisplay(c))}」を一時停止または再開"><i></i></button>
          <button class="icon-btn" type="button" data-act="rm-clause" data-id="${c.id}" aria-label="条件「${esc(clauseDisplay(c))}」を削除">${ICON.x}</button>
        </li>`;
      })
      .join("");

    const unsetRow = S.yearUnset
      ? `<li class="ledger-row" data-unset="1">
          <span class="ledger-join">${S.clauses.length ? "かつ(固定)" : "条件"}</span>
          <span class="t-plate" data-kind="year">年</span>
          <span class="ledger-val">制作年が未設定（スキャン待機中を除く）</span>
          <span class="ledger-n">${fmtN(filterWith([], "all", true).length)}曲</span>
          <span aria-hidden="true"></span>
          <button class="icon-btn" type="button" data-act="toggle-unset" aria-label="「制作年が未設定」を削除">${ICON.x}</button>
        </li>`
      : "";

    let warnHTML = "";
    if (hasContradiction) {
      warnHTML = `<div class="org-warn" role="alert">
        <span>1曲に制作年は1つしかないため、現在の組み合わせでは一致する曲が0件になります。</span>
        <div class="org-warn-acts">
          ${S.mode === "all" && yearKeys.length >= 2 && !S.yearUnset ? `<button class="btn small" type="button" data-act="set-mode" data-v="any">どれかに一致 (OR) に切替 (${fmtN(anyCount)}曲)</button>` : ""}
          ${S.yearUnset ? `<button class="btn small" type="button" data-act="toggle-unset">「制作年が未設定」を外す</button>` : ""}
        </div>
      </div>`;
    } else if (anyWithUnsetWarning) {
      warnHTML = `<div class="org-warn" role="status">
        <span>「制作年が未設定」は常にAND条件のため、指定した制作年条件と両立しません。</span>
      </div>`;
    }

    return `
      <div class="org-sentence">
        <span>${sentence}</span>
      </div>
      <div class="org-controls">
        <span class="seg" role="radiogroup" aria-label="条件の一致方法">
          <button type="button" role="radio" data-act="set-mode" data-v="all" aria-checked="${S.mode === "all"}">すべてに一致 (${fmtN(allCount)})</button>
          <button type="button" role="radio" data-act="set-mode" data-v="any" aria-checked="${S.mode === "any"}">どれかに一致 (${fmtN(anyCount)})</button>
        </span>
        <button class="unset-pill" type="button" data-act="toggle-unset" aria-pressed="${S.yearUnset}">制作年が未設定（常にAND）</button>
      </div>
      ${warnHTML}
      ${rowsHTML || unsetRow ? `<ul class="ledger" aria-label="条件一覧">${rowsHTML}${unsetRow}</ul>` : '<p class="lens-empty">条件がありません。</p>'}
      <p class="proposal-note">※「一時停止」は条件を削除せず結果の変化を試すUI提案機能です（検索ロジック自体は現行の全体AND/ORと年未設定ANDに準拠）。</p>
    `;
  }

  // ---- Render: Results & 0-Match Recovery ---------------------------------
  function splitTitle(t) {
    const m = t.match(/^(.*?)(\s*[\(（〜~].*)$/);
    return m && m[1] ? [m[1], m[2]] : [t, ""];
  }

  function rowHTML(s) {
    const d = playlists.find((p) => p.id === S.dest);
    const inDest = L[S.dest].filter((x) => x.id === s.id).length;
    const isFav = d.kind === "fav";
    const playing = s.id === nowPlaying.id;
    const [main, mix] = splitTitle(s.title);
    const yr = trackYear(s);
    const tags = trackTags(s);
    const twinCnt = (twinGroups.get(twinKey(s)) || []).length;
    const open = S.open === s.id;
    const justAdded = S.lastAdded && S.lastAdded.id === s.id && S.lastAdded.dest === S.dest;

    let state = "";
    if (s.missing) state = '<span class="st bad">ファイルなし</span>';
    else if (!s.funkot && s.analyzed) state = '<span class="st muted">Funkot以外</span>';
    else if (justAdded && !isFav) state = `<span class="st in">✓ ${esc(d.name)}の${S.lastAdded.pos}番目</span>`;
    else if (inDest) state = `<span class="st in">${isFav ? "♥ 登録済み" : `✓ ${esc(d.name)}にあり`}</span>`;

    // In OR mode, display matched terms on row to differentiate why each track matched
    const activeKeys = new Set(S.clauses.filter((c) => c.on).map((c) => c.key));
    const hits = [];
    if (S.mode === "any") {
      if (yr && activeKeys.has(FK.yearKey(yr))) hits.push(`${yr}年`);
      for (const tg of tags) {
        if (activeKeys.has(tg.key)) hits.push(tg.value);
      }
    }

    const titleHtml = s.untitled
      ? `<span class="row-title is-untitled">${esc(s.title)}.${s.fmt.toLowerCase()}</span>`
      : `<span class="row-title">${esc(main)}${mix ? `<span class="mix">${esc(mix)}</span>` : ""}</span>`;
    const canAdd = !s.missing && s.funkot;
    const addLabel = !canAdd
      ? `「${s.title}」は${s.missing ? "ファイルが見つからない" : "自動選曲対象外"}のため追加できません`
      : isFav
      ? inDest
        ? `「${s.title}」をお気に入りから外す`
        : `「${s.title}」をお気に入りに登録`
      : `「${s.title}」を${d.name}に追加`;
    const addIcon = isFav ? (inDest ? ICON.heart : ICON.heartO) : justAdded ? ICON.check : ICON.plus;
    const sel = S.selected.has(s.id);
    const accessibleName = `${s.untitled ? `${s.title}.${s.fmt.toLowerCase()}` : s.title}、${s.artist || "アーティスト不明"}${playing ? "、再生中" : ""}`;

    return `<li class="row${open ? " is-open" : ""}${S.selectMode ? " is-select" : ""}${S.active === s.id ? " is-active" : ""}${playing ? " is-playing" : ""}" data-id="${s.id}" style="--dest:${INK[d.ink]}">
      ${S.selectMode ? `<button class="row-check" type="button" role="checkbox" aria-checked="${sel}" data-act="sel" data-id="${s.id}" aria-label="「${esc(s.title)}」を選択"><i></i></button>` : ""}
      <span class="row-mark" aria-hidden="true">${playing ? '<span class="eq"><i></i><i></i><i></i></span>' : ""}</span>
      <button class="row-main" type="button" data-act="open-detail" data-id="${s.id}" aria-expanded="${open}" aria-label="${esc(accessibleName)}。詳細を開く">
        ${titleHtml}
        <span class="row-sub">
          <span class="row-artist${s.artist ? "" : " is-missing"}">${esc(s.artist || "アーティスト不明")}</span>
          ${twinCnt > 1 ? `<span class="row-twin">${s.fmt}・同名${twinCnt}件</span>` : ""}
          <span class="narrow-meta">${yr ? `${yr}年` : "年なし"}・${fmtDur(s.dur)}</span>
          ${state}
          ${hits.length ? `<span class="row-why">${hits.slice(0, 3).map((t) => `<span class="hit">${esc(t)}</span>`).join("")}</span>` : ""}
        </span>
      </button>
      <span class="row-meta"><span>${yr || "—"}</span><span class="dur">${fmtDur(s.dur)}</span></span>
      <button class="add${inDest && isFav ? " is-done" : ""}${justAdded ? " is-just" : ""}" type="button" data-act="add" data-id="${s.id}" aria-label="${esc(addLabel)}" ${canAdd ? "" : 'aria-disabled="true"'} title="${esc(addLabel)}"><i>${addIcon}</i></button>
    </li>`;
  }

  function renderResults() {
    const d = playlists.find((p) => p.id === S.dest);
    app.style.setProperty("--dest", INK[d.ink]);
    const bar = $("#resultsBar");
    const list = S.sim === "error" ? lastGood : result;
    const activeCount = S.clauses.filter((c) => c.on).length + (S.yearUnset ? 1 : 0);
    const n = S.sim === "loading" ? "…" : fmtN(list.length);
    const what = !activeCount ? "すべての曲" : activeCount === 1 ? "条件に一致" : S.mode === "all" ? `${activeCount}条件すべてに一致` : `${activeCount}条件のどれかに一致`;
    const count = `<span class="rb-count" id="rbCount"><b>${n}</b><span>曲</span><small>${S.sim === "error" ? "前回の結果" : S.sim === "loading" ? "照合中" : what}</small></span>`;
    const destChip = `<button class="dest-chip" type="button" data-act="open-dock" aria-label="追加先: ${esc(d.name)}。押すと変える" style="--dest:${INK[d.ink]}"><i aria-hidden="true"></i><span class="lbl">追加先</span><span class="nm">${esc(d.name)}</span>${ICON.chev}</button>`;

    if (S.selectMode) {
      const visibleIds = new Set(list.map((s) => s.id));
      const visibleSelected = [...S.selected].filter((id) => visibleIds.has(id));
      const hiddenSelectedCount = S.selected.size - visibleSelected.length;
      const editableCount = visibleSelected.filter((id) => byId.get(id)?.content_hash).length;
      const enqueueCount = visibleSelected.filter((id) => {
        const s = byId.get(id);
        return s && !s.missing && s.funkot;
      }).length;
      bar.innerHTML = `
        <span class="rb-sel" role="status">
          表示中の選択 ${visibleSelected.length}曲
          ${hiddenSelectedCount ? `<small>検索外の選択 ${hiddenSelectedCount}曲（タグ一括には含みません）</small>` : ""}
        </span>
        <span class="grow"></span>
        <button class="rb-btn" type="button" data-act="sel-all">表示中を選択</button>
        <button class="rb-btn" type="button" data-act="edit-selected" ${editableCount ? "" : "disabled"} title="${editableCount ? "表示中かつ選択中の曲のタグを編集" : "識別が確定している曲を選ぶと編集できます"}">${ICON.tag}タグを編集 (${editableCount})</button>
        <button class="rb-primary" type="button" data-act="add-sel" ${enqueueCount ? "" : "disabled"} style="--dest:${INK[d.ink]}">${ICON.plus}${esc(d.name)}に追加 (${enqueueCount})</button>
        <button class="rb-btn" type="button" data-act="sel-end">完了</button>
      `;
    } else {
      const sortOpts = Object.entries(SORTS)
        .map(([k, [nm]]) => `<option value="${k}"${k === S.sort ? " selected" : ""}>${nm}</option>`)
        .join("");
      bar.innerHTML = `${count}<span class="grow"></span>
        <span class="rb-tools"><label class="vh" for="sortSel">並び順</label><select id="sortSel">${sortOpts}</select><button class="rb-btn" type="button" data-act="sel-start">${ICON.select}まとめて選ぶ</button></span>
        ${destChip}
        <span class="menu-wrap rb-more"><button class="icon-btn" type="button" data-act="rb-menu" aria-haspopup="menu" aria-expanded="${!!S.rbMenu}" aria-label="並び順とまとめて選ぶ"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 6h18v2H3zm4 5h10v2H7zm3 5h4v2h-4z"/></svg></button>
          <span class="menu" role="menu" ${S.rbMenu ? "" : "hidden"}>${Object.entries(SORTS).map(([k, [nm]]) => `<button type="button" role="menuitemradio" aria-checked="${k === S.sort}" data-act="sort-to" data-v="${k}">${nm}</button>`).join("")}<button type="button" role="menuitem" data-act="sel-start" class="sep">まとめて選ぶ</button></span></span>`;
    }

    const rows = $("#rows");
    const empty = $("#rowsEmpty");
    $("#results").classList.toggle("is-stale", S.sim === "error");
    if (S.sim === "loading") {
      rows.innerHTML = Array.from({ length: 7 }, () => '<li class="skeleton" aria-hidden="true"><span></span><span><i class="t"></i><i class="a"></i></span><span></span></li>').join("");
      empty.hidden = true;
      return;
    }
    if (!list.length) {
      rows.innerHTML = "";
      empty.hidden = false;
      empty.innerHTML = emptyHTML();
      return;
    }
    empty.hidden = true;
    rows.innerHTML = list.slice(0, S.limit).map(rowHTML).join("");
  }

  function emptyHTML() {
    const active = S.clauses.filter((c) => c.on);
    const hasYearConflict = FK.hasYearAndConflict(
      active.filter((c) => c.kind !== "text").map((c) => c.key),
      S.mode,
      S.yearUnset
    );
    const relaxButtons = [];
    for (const c of active) {
      const n = filterWith(
        S.clauses.map((x) => (x.id === c.id ? { ...x, on: false } : x)),
        S.mode,
        S.yearUnset
      ).length;
      if (n > 0) {
        relaxButtons.push({
          html: `<span class="what"><s>${esc(clauseDisplay(c))}</s> を一時停止</span><span class="n">${fmtN(n)}曲</span>`,
          act: `data-act="toggle-clause" data-id="${c.id}"`,
          n,
        });
      }
    }
    if (S.yearUnset) {
      const n = filterWith(S.clauses, S.mode, false).length;
      if (n > 0) {
        relaxButtons.push({
          html: `<span class="what"><s>制作年が未設定</s> を外す</span><span class="n">${fmtN(n)}曲</span>`,
          act: `data-act="toggle-unset"`,
          n,
        });
      }
    }
    relaxButtons.sort((a, b) => b.n - a.n);

    const anyMatches = S.mode === "all" ? filterWith(S.clauses, "any", S.yearUnset).length : 0;

    return `
      <h3>${hasYearConflict ? "制作年の条件が重なっているため一致する曲がありません" : "一致する曲がありません"}</h3>
      <p>${hasYearConflict ? "1曲に制作年は1つだけです。どちらかの年に合わせるには「どれかに一致」に切り替えるか、条件を調整してください。" : "条件を少しゆるめると、次の曲が見つかります。"}</p>
      <div class="relax">
        ${anyMatches > 0 ? `<button type="button" data-act="set-mode" data-v="any"><span class="what"><b>どれかに一致 (OR)</b> に切り替える</span><span class="n">${fmtN(anyMatches)}曲</span></button>` : ""}
        ${relaxButtons.slice(0, 4).map((b) => `<button type="button" ${b.act}>${b.html}</button>`).join("")}
        <button type="button" data-act="clear-all"><span class="what">条件をすべて解除する</span><span class="n">${fmtN(songs.length)}曲</span></button>
      </div>
    `;
  }

  // ---- Render: Dock & Target B Right Detail Drawer ------------------------
  function renderDock() {
    const d = playlists.find((p) => p.id === S.dest);
    const list = L[S.dest];
    const dock = $("#dock");
    dock.style.setProperty("--dest", INK[d.ink]);
    const manual = list.filter((x) => !x.auto);
    const auto = list.filter((x) => x.auto);
    const tail = (arr, startPos) =>
      arr
        .map((x, i) => {
          const s = byId.get(x.id);
          return `<li class="${x.fresh ? "is-new" : ""}${x.auto ? " auto" : ""}"><span class="pos">${startPos + i}</span><span><span class="t">${esc(s.title)}</span><span class="a">${esc(s.artist || "アーティスト不明")}</span></span></li>`;
        })
        .join("");
    let tailHTML;
    if (d.kind === "queue") {
      const shown = manual.slice(-8);
      tailHTML =
        tail(shown, manual.length - shown.length + 1) +
        (auto.length ? `<li class="boundary">ここから自動選曲（手動で選んだ曲の後に続きます）</li>` + tail(auto, manual.length + 1) : "");
    } else {
      const shown = list.slice(-10);
      tailHTML = tail(shown, list.length - shown.length + 1);
    }
    const listOpen = S.destList || S.dockOpen;
    dock.innerHTML = `
      <button class="icon-btn dock-close" type="button" data-act="close-dock" aria-label="追加先を閉じる">${ICON.x}</button>
      <div class="dock-head">
        <div class="dock-label">追加先 <span>曲の ＋ でここに入ります</span></div>
        <div class="dock-dest"><span class="dock-swatch" aria-hidden="true"></span><span class="dock-name" id="dockName">${esc(d.name)}</span><button class="dock-change" type="button" data-act="dest-list" aria-expanded="${!!listOpen}" aria-controls="dests">変える</button></div>
        <div class="dock-n">${d.kind === "queue" ? `手で選んだ曲 <b>${manual.length}</b>・自動選曲 <b>${auto.length}</b>` : `<b>${list.length}</b>曲`}${S.dest === "queue" ? '<span class="src">再生中のリスト</span>' : ""}</div>
      </div>
      <ul class="dests" id="dests" role="radiogroup" aria-label="追加先を選ぶ" ${listOpen ? "" : "hidden"}>
        ${playlists.map((p) => `<li><button class="dest" type="button" role="radio" aria-checked="${p.id === S.dest}" data-act="dest" data-id="${p.id}" data-kind="${p.kind}" style="--c:${INK[p.ink]}"><i></i><span>${esc(p.name)}${p.id === "queue" ? '<span class="src">再生中</span>' : ""}</span><span class="n">${fmtN(L[p.id].length)}</span></button></li>`).join("")}
      </ul>
      <div class="dock-tail-head"><span>${d.kind === "fav" ? "最近登録した曲" : "末尾の曲"}</span><span>${d.kind === "queue" ? "自動選曲の前に入ります" : ""}</span></div>
      <ol class="tail">${tailHTML}</ol>`;
  }

  function renderDetailDrawer() {
    const drawer = $("#detailDrawer");
    const song = S.open !== null ? byId.get(S.open) : null;
    app.classList.toggle("detail-open", !!song);
    drawer.hidden = !song;
    if (!song) {
      drawer.innerHTML = "";
      return;
    }

    const st = trackState(song);
    const d = playlists.find((p) => p.id === S.dest);
    const yr = trackYear(song);
    const tags = trackTags(song);
    const fav = L.fav.some((x) => x.id === song.id);
    const activeKeys = new Set(S.clauses.map((c) => c.key));

    // Year Layer 1 text & conflict hint
    let yearText = yr ? `${yr}年` : st?.metadata_status === "pending" ? "スキャン待機中" : "未設定";
    if (yr && st?.manual.year.mode === "set") yearText += "（指定）";
    else if (!yr && st?.manual.year.mode === "unset") yearText = "未設定（固定）";

    const hasYearIssue = st && st.year_status !== "resolved" && st.year_status !== "missing" && st.manual.year.mode === "auto";
    const yearWarnHTML = hasYearIssue
      ? `<div class="detail-year-warn">
          <span>${st.year_status === "conflict" ? "候補が競合" : st.year_status === "future" ? "未来の年候補" : "無効な年候補"}</span>
          <button class="btn small" type="button" data-act="open-editor-single" data-id="${song.id}" data-focus-year="1">年を選ぶ</button>
        </div>`
      : "";

    const statusNotes = [];
    if (song.missing) statusNotes.push('<p class="editor-alert" style="margin:0">ファイルが見つからないため再生・追加できません</p>');
    if (!song.funkot && song.analyzed) statusNotes.push('<p class="editor-status" style="margin:0">Funkot以外の曲です（再生待ち追加対象外・タグ編集は可能）</p>');
    if (!song.content_hash) statusNotes.push('<p class="editor-status" style="margin:0">識別値の確認中のためタグ編集はまだできません</p>');

    // Unified tag list (NO genre/custom heading, NO origin badges!)
    const manyTags = tags.length > 16;
    const fq = S.detailTagFilter.trim().toLowerCase();
    const filteredTags = fq ? tags.filter((t) => t.value.toLowerCase().includes(fq)) : tags;
    const shownTags = manyTags && !fq && !S.detailTagsExpanded ? filteredTags.slice(0, 12) : filteredTags;
    const remainingTags = filteredTags.length - shownTags.length;

    const tagsHTML = tags.length
      ? `${manyTags ? `<input class="detail-tag-filter" id="detailTagFilter" type="search" value="${esc(S.detailTagFilter)}" placeholder="この曲のタグを絞り込む（${tags.length}件）" aria-label="この曲のタグを絞り込む">` : ""}
        <div class="detail-tags">
          ${shownTags
            .map((t) => {
              const hit = activeKeys.has(t.key);
              return `<button class="chip${hit ? " is-hit" : ""}" type="button" data-act="toggle-detail-tag" data-key="${esc(t.key)}" data-val="${esc(t.value)}" aria-pressed="${hit}" aria-label="タグ「${esc(t.value)}」で絞り込む"><span>${esc(t.value)}</span></button>`;
            })
            .join("")}
        </div>
        ${remainingTags > 0 ? `<div><button class="btn small" type="button" data-act="expand-detail-tags">残り ${remainingTags}件のタグをすべて表示</button></div>` : ""}`
      : `<p class="lens-empty">タグはまだ付いていません。</p>`;

    // Identical content_hash copies & same-title different-format twins
    const sameHashCopies = song.content_hash ? (byHashGroups.get(song.content_hash) || []).filter((x) => x.id !== song.id) : [];
    const formatTwins = (twinGroups.get(twinKey(song)) || []).filter((x) => x.id !== song.id && x.content_hash !== song.content_hash);
    let copiesHTML = "";
    if (sameHashCopies.length || formatTwins.length) {
      copiesHTML = `<section class="detail-sec">
        <h3>同じ曲・別ファイル</h3>
        <div class="twins">
          ${sameHashCopies
            .map(
              (c) => `<div class="twin">
                <div class="twin-main"><b>${c.fmt}・同一内容のコピー（タグ共有）</b><div class="twin-path">${esc(c.path)}</div></div>
                <button class="btn small" type="button" data-act="open-detail" data-id="${c.id}">開く</button>
                <button class="add" type="button" data-act="add" data-id="${c.id}" style="--dest:${INK[d.ink]}" aria-label="${esc(c.path)}を${esc(d.name)}に追加"><i>${ICON.plus}</i></button>
              </div>`
            )
            .join("")}
          ${formatTwins
            .map(
              (tw) => `<div class="twin">
                <div class="twin-main"><b>${tw.fmt}・別ファイル（タグは別管理）</b> ${fmtDur(tw.dur)} · ${tw.plays}回<div class="twin-path">${esc(tw.path)}</div></div>
                <button class="btn small" type="button" data-act="open-detail" data-id="${tw.id}">開く</button>
                <button class="add" type="button" data-act="add" data-id="${tw.id}" style="--dest:${INK[d.ink]}" aria-label="${tw.fmt}版を${esc(d.name)}に追加"><i>${ICON.plus}</i></button>
              </div>`
            )
            .join("")}
        </div>
      </section>`;
    }

    // Layer 2 technical details (<details>)
    const manualModeLabel = st ? { auto: "自動", set: "手動指定", unset: "未設定固定" }[st.manual.year.mode] : "—";
    const candidatesHTML = st?.candidates.length
      ? st.candidates
          .map((c) => `<div>${SEMANTIC_LABEL[c.semantic] || c.semantic}: <code>${esc(c.raw_key)}=${esc(c.raw_value)}</code></div>`)
          .join("")
      : "なし";
    const originsHTML = tags.length
      ? `<div class="origin-list">${tags.map((t) => `<div class="origin-row"><span>${esc(t.value)}</span><span>${ORIGIN_LABEL[t.origin]}</span></div>`).join("")}</div>`
      : "なし";

    const canEdit = !!song.content_hash && snapshot.ready;
    const canAdd = !song.missing && song.funkot;

    drawer.innerHTML = `
      <div class="detail-head">
        <button class="icon-btn detail-back" type="button" data-act="close-detail" aria-label="曲一覧に戻る">${ICON.back}</button>
        <span class="detail-head-title">曲の詳細</span>
        <button class="icon-btn" type="button" data-act="close-detail" aria-label="詳細を閉じる">${ICON.x}</button>
      </div>
      <div class="detail-scroll" id="detailScroll">
        <div>
          <h2 class="detail-title">${esc(song.untitled ? `${song.title}.${song.fmt.toLowerCase()}` : song.title)}</h2>
          <p class="detail-artist${song.artist ? "" : " is-missing"}">${esc(song.artist || "アーティスト不明")}</p>
        </div>
        ${statusNotes.join("")}
        <dl class="detail-facts">
          <div><dt>制作年</dt><dd>${esc(yearText)}${yearWarnHTML}</dd></div>
          <div><dt>長さ・形式</dt><dd>${fmtDur(song.dur)} · ${esc(song.fmt)}</dd></div>
          <div><dt>再生回数</dt><dd>${song.plays}回</dd></div>
          <div><dt>保存先フォルダ</dt><dd>${esc(song.folder)}</dd></div>
        </dl>
        <div class="detail-actions">
          ${d.kind !== "fav" ? `<button class="btn dest-add" type="button" data-act="add" data-id="${song.id}" ${canAdd ? "" : "disabled"}>${ICON.plus}${esc(d.name)}に追加</button>` : ""}
          <button class="btn" type="button" data-act="fav" data-id="${song.id}" aria-pressed="${fav}">${fav ? ICON.heart : ICON.heartO}${fav ? "お気に入り済み" : "お気に入り"}</button>
          <button class="btn" type="button" data-act="open-editor-single" data-id="${song.id}" ${canEdit ? "" : "disabled"}>${ICON.tag}タグを編集</button>
        </div>
        <section class="detail-sec">
          <div class="detail-sec-head">
            <h3>タグ (${tags.length}件)</h3>
          </div>
          ${tagsHTML}
        </section>
        ${copiesHTML}
        <details class="detail-tech" id="detailTech" ${S.detailTechOpen ? "open" : ""}>
          <summary>ファイル・メタデータ詳細</summary>
          <dl class="tech-dl">
            <dt>ファイルパス</dt><dd><span>${esc(song.path)}</span> <button class="btn small" type="button" data-act="copy-path" data-path="${esc(song.path)}">パスをコピー</button></dd>
            <dt>識別値 (hash)</dt><dd>${song.content_hash ? `<code>${esc(song.content_hash)}</code>（共有 ${byHashGroups.get(song.content_hash)?.length || 1}件）` : "未確定"}</dd>
            <dt>制作年の状態</dt><dd>設定: ${manualModeLabel} · 自動値: ${st?.auto_year ?? "なし"} · 判定: ${st?.year_status ?? "—"} · 読込: ${st?.metadata_status ?? "—"}</dd>
            <dt>年の候補</dt><dd>${candidatesHTML}</dd>
            <dt>タグの由来</dt><dd>${originsHTML}</dd>
            ${st?.manual.suppressed_auto_tags.length ? `<dt>除外済み自動タグ</dt><dd>${st.manual.suppressed_auto_tags.map(esc).join("、")}</dd>` : ""}
            ${st?.diagnostics.length ? `<dt>診断情報</dt><dd>${st.diagnostics.map(esc).join(" / ")}</dd>` : ""}
          </dl>
          <p class="proposal-note">タグはプレイヤー内（track-tags.json）のみで管理され、音源ファイルは書き換えません。</p>
        </details>
      </div>
    `;

    const dtf = $("#detailTagFilter");
    if (dtf) {
      dtf.addEventListener("input", (e) => {
        const pos = e.target.selectionStart;
        S.detailTagFilter = e.target.value;
        renderDetailDrawer();
        const next = $("#detailTagFilter");
        if (next) {
          next.focus();
          next.setSelectionRange(pos, pos);
        }
      });
    }
    const dt = $("#detailTech");
    if (dt) {
      dt.addEventListener("toggle", () => {
        S.detailTechOpen = dt.open;
      });
    }
  }

  // ---- Target C: Tag Editor Modal -----------------------------------------
  let E = null; // active editor draft state

  function summarizeBulkTags(states) {
    const map = new Map();
    for (const st of states) {
      const seen = new Set();
      for (const t of st.effective) {
        if (t.kind !== "tag" || seen.has(t.key)) continue;
        seen.add(t.key);
        const cur = map.get(t.key);
        if (cur) {
          cur.count += 1;
          if (cur.tag.origin !== t.origin) cur.tag.origin = "both";
        } else {
          map.set(t.key, { tag: { ...t }, count: 1 });
        }
      }
    }
    return [...map.values()].sort((a, b) => (a.tag.key < b.tag.key ? -1 : a.tag.key > b.tag.key ? 1 : 0));
  }

  function openEditor(targetSongs, opts = {}) {
    const visibleValid = targetSongs.filter((s) => !!s.content_hash);
    if (!visibleValid.length) {
      toast("識別が確定している曲がないためタグを編集できません");
      return;
    }
    const targets = visibleValid.map((s) => ({ path: s.path, expected_hash: s.content_hash }));
    const displayed = visibleValid.map((s) => JSON.parse(JSON.stringify(trackState(s))));
    const single = displayed.length === 1;
    const initYearMode = single ? displayed[0].manual.year.mode : "unchanged";
    const initYearVal =
      single && displayed[0].manual.year.mode === "set"
        ? String(displayed[0].manual.year.value)
        : single && displayed[0].auto_year
        ? String(displayed[0].auto_year)
        : "";

    E = {
      targets,
      songs: visibleValid,
      hiddenSelectedCount: opts.hiddenSelectedCount || 0,
      expectedRevision: snapshot.revision,
      displayed,
      initialYearMode: initYearMode,
      initialYearValue: single && displayed[0].manual.year.mode === "set" ? displayed[0].manual.year.value : null,
      yearMode: initYearMode,
      yearInput: initYearVal,
      add: [],
      remove: [],
      input: "",
      tagListFilter: "",
      tagListScope: "all",
      tagListExpanded: false,
      detailsOpen: !!opts.detailsOpen,
      saving: false,
      reloading: false,
      reloaded: false,
      error: null,
      confirmDiscard: false,
      opener: opts.opener || document.activeElement,
    };

    const dlg = $("#tagEditorDialog");
    buildEditorDOM();
    updateEditorDynamicParts();
    if (!dlg.open) dlg.showModal();
    if (opts.focusYear) {
      const targetBtn = dlg.querySelector('[data-act="ed-year-mode"][data-v="set"]');
      targetBtn?.focus();
    } else {
      $("#editorTagAddInput")?.focus();
    }
  }

  function isEditorDirty() {
    if (!E) return false;
    const single = E.displayed.length === 1;
    const yearChanged = single
      ? E.yearMode !== E.initialYearMode || (E.yearMode === "set" && Number(E.yearInput) !== E.initialYearValue)
      : E.yearMode !== "unchanged";
    return yearChanged || E.add.length > 0 || E.remove.length > 0 || E.input.trim().length > 0;
  }

  function closeEditor(force = false) {
    if (!E || E.saving || E.reloading) return;
    if (!force && isEditorDirty() && !E.confirmDiscard) {
      E.confirmDiscard = true;
      updateEditorDynamicParts();
      $("#editorDiscardStay")?.focus();
      return;
    }
    const opener = E.opener;
    E = null;
    const dlg = $("#tagEditorDialog");
    if (dlg.open) dlg.close();
    if (opener && opener.isConnected) {
      opener.focus({ preventScroll: true });
    } else if (S.open !== null) {
      $(`#detailDrawer [data-act="open-editor-single"]`)?.focus({ preventScroll: true });
    }
  }

  function buildEditorDOM() {
    const dlg = $("#tagEditorDialog");
    const single = E.songs.length === 1;
    const uniqueHashes = new Set(E.targets.map((t) => t.expected_hash));
    const titleText = single ? E.songs[0].title : `${E.songs.length}曲のタグをまとめて編集`;
    let scopeHtml = "";
    if (single) {
      const copyCount = (byHashGroups.get(E.targets[0].expected_hash) || []).length;
      scopeHtml = `<p class="editor-sub">${esc(E.songs[0].artist || "アーティスト不明")}</p>` +
        (copyCount > 1 ? `<div class="editor-scope">同じ音源ファイルのコピー ${copyCount}件に保存内容が共有されます</div>` : "");
    } else {
      const parts = [`表示中かつ選択中の ${E.targets.length}曲`];
      if (uniqueHashes.size !== E.targets.length) parts.push(`同一内容のコピーをまとめ ${uniqueHashes.size}件の記録として保存`);
      if (E.hiddenSelectedCount > 0) parts.push(`検索外の選択 ${E.hiddenSelectedCount}曲は対象外`);
      scopeHtml = `<div class="editor-scope">${parts.join(" · ")}</div>`;
    }

    dlg.innerHTML = `
      <form class="editor-form" id="editorForm" novalidate>
        <div class="editor-head">
          <div class="editor-head-top">
            <h2 id="editorTitle">${single ? `タグを編集: ${esc(titleText)}` : esc(titleText)}</h2>
            <button class="icon-btn" type="button" data-act="ed-close" aria-label="編集を閉じる">${ICON.x}</button>
          </div>
          ${scopeHtml}
          <div id="editorTopNotices"></div>
        </div>
        <div class="editor-body" id="editorBody">
          <section class="editor-sec" id="editorYearSec"></section>
          <section class="editor-sec">
            <div class="editor-sec-head">
              <h3>タグ</h3>
              <span class="editor-year-cur" id="editorTagCountNote"></span>
            </div>
            <div class="tag-add-wrap">
              <div class="tag-add-row">
                <input class="tag-add-input" id="editorTagAddInput" type="text" autocomplete="off"
                  placeholder="タグ名を入力して追加（Enter）" aria-label="追加するタグ名">
                <button class="btn" type="button" id="editorTagAddBtn" data-act="ed-add-tag">追加</button>
              </div>
              <div id="editorAddFeedback"></div>
              <ul class="ac-list" id="editorAcList" hidden aria-label="タグ候補"></ul>
            </div>
            <div id="editorDiffStrip"></div>
            <div id="editorTagListWrap"></div>
          </section>
          <details class="detail-tech" id="editorDetails" ${E.detailsOpen ? "open" : ""}>
            <summary id="editorDetailsSummary">由来・除外済み・詳細</summary>
            <div id="editorDetailsBody"></div>
          </details>
        </div>
        <div class="editor-foot" id="editorFoot"></div>
      </form>
    `;

    const addInp = $("#editorTagAddInput");
    addInp.addEventListener("input", () => {
      E.input = addInp.value;
      E.confirmDiscard = false;
      renderEditorAutocomplete();
      renderEditorFooter();
    });
    addInp.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        addTagFromInput();
      }
    });
    $("#editorDetails").addEventListener("toggle", (e) => {
      E.detailsOpen = e.currentTarget.open;
    });
    $("#editorForm").addEventListener("submit", (e) => {
      e.preventDefault();
      void saveEditor();
    });
  }

  function addTagValue(raw) {
    const norm = FK.normalizeTag(raw);
    if (!norm.ok) {
      E.error = "invalid_input";
      updateEditorDynamicParts();
      return;
    }
    const k = FK.asciiFold(norm.value);
    E.remove = E.remove.filter((t) => FK.asciiFold(t) !== k);
    const alreadyEffective = E.displayed.every((st) => st.effective.some((t) => t.kind === "tag" && FK.asciiFold(t.value) === k));
    if (!alreadyEffective && !E.add.some((t) => FK.asciiFold(t) === k)) {
      E.add.push(norm.value);
    }
    E.input = "";
    const inp = $("#editorTagAddInput");
    if (inp) inp.value = "";
    E.error = null;
    E.confirmDiscard = false;
    updateEditorDynamicParts();
    inp?.focus();
  }

  function addTagFromInput() {
    if (!E || !E.input.trim()) return;
    addTagValue(E.input);
  }

  function toggleRemoveTag(val) {
    const k = FK.asciiFold(val);
    E.add = E.add.filter((t) => FK.asciiFold(t) !== k);
    if (E.remove.some((t) => FK.asciiFold(t) === k)) {
      E.remove = E.remove.filter((t) => FK.asciiFold(t) !== k);
    } else {
      E.remove.push(val);
    }
    E.error = null;
    E.confirmDiscard = false;
    updateEditorDynamicParts();
  }

  function renderEditorAutocomplete() {
    const listEl = $("#editorAcList");
    const fbEl = $("#editorAddFeedback");
    if (!listEl || !fbEl || !E) return;
    const raw = E.input.trim();
    if (!raw) {
      listEl.hidden = true;
      listEl.innerHTML = "";
      fbEl.innerHTML = "";
      return;
    }

    const norm = FK.normalizeTag(raw);
    if (!norm.ok && norm.error === "too_long") {
      fbEl.innerHTML = `<p class="editor-alert" style="margin:0">タグは128文字以内にしてください（現在 ${[...raw].length}文字）。</p>`;
    } else if (E.displayed.length === 1) {
      const k = norm.ok ? FK.asciiFold(norm.value) : "";
      const st = E.displayed[0];
      const suppressed = st.manual.suppressed_auto_tags.find((t) => FK.asciiFold(t) === k);
      const exists = st.effective.some((t) => t.kind === "tag" && FK.asciiFold(t.value) === k);
      if (suppressed) {
        fbEl.innerHTML = `<div class="editor-status"><span>「${esc(suppressed)}」は除外済みの自動タグです。</span><button class="btn small" type="button" data-act="ed-restore-tag" data-val="${esc(suppressed)}">除外を解除して戻す</button></div>`;
      } else if (exists && !E.remove.some((t) => FK.asciiFold(t) === k)) {
        fbEl.innerHTML = `<p class="proposal-note">「${esc(norm.value)}」はすでに付いています。</p>`;
      } else {
        fbEl.innerHTML = "";
      }
    } else {
      fbEl.innerHTML = "";
    }

    const fq = foldSearch(raw);
    const matches = tagIndex.candidates
      .filter((c) => c.kind === "tag" && foldSearch(c.value).includes(fq))
      .sort((a, b) => b.count - a.count)
      .slice(0, 6);

    if (!matches.length) {
      listEl.hidden = true;
      listEl.innerHTML = "";
      return;
    }
    listEl.hidden = false;
    listEl.innerHTML = matches
      .map(
        (m) => `<li><button class="ac-item" type="button" data-act="ed-pick-ac" data-val="${esc(m.value)}"><span>${esc(m.value)}</span><span class="n">${fmtN(m.count)}曲</span></button></li>`
      )
      .join("");
  }

  function updateEditorDynamicParts() {
    if (!E) return;
    const readOnly = !snapshot.ready;
    const busy = E.saving || E.reloading;
    const single = E.displayed.length === 1;
    const changedElsewhere = !!E.expectedRevision && snapshot.revision !== E.expectedRevision;
    const identityBlocked = E.error === "identity_changed" || E.error === "identity_unavailable";

    // Top notices
    const notices = [];
    if (readOnly) notices.push(`<div class="editor-alert" role="alert">タグ保存先が読み取り専用のため変更を保存できません（${esc(snapshot.store_status)}）。</div>`);
    if (changedElsewhere && !E.error) {
      notices.push(`<div class="editor-status" role="status"><span>バックグラウンドでタグが更新されました。</span><button class="btn small" type="button" data-act="ed-reload" ${busy ? "disabled" : ""}>最新を再読込</button></div>`);
    }
    $("#editorTopNotices").innerHTML = notices.join("");

    // Year section
    const effYears = new Set(E.displayed.map((st) => st.effective.find((t) => t.kind === "year")?.value ?? null));
    const curYearLabel = effYears.size === 1 ? ([...effYears][0] ? `${[...effYears][0]}年` : "未設定") : "混在";
    const yearModes = single
      ? [
          ["auto", "自動"],
          ["set", "指定"],
          ["unset", "未設定固定"],
        ]
      : [
          ["unchanged", "変更しない"],
          ["auto", "自動"],
          ["set", "指定"],
          ["unset", "未設定固定"],
        ];

    const yearIssue = single && E.displayed[0].year_status !== "resolved" && E.displayed[0].year_status !== "missing";
    let candsHTML = "";
    if (yearIssue) {
      const cands = E.displayed[0].candidates;
      candsHTML = `<div class="cand-box">
        <strong>自動の制作年を確定できません（${{ conflict: "候補が競合", future: "未来の年", invalid: "無効な値" }[E.displayed[0].year_status]}）</strong>
        ${cands
          .map((c) => {
            const parsed = FK.parseYear(c.raw_value);
            const isFuture = parsed !== null && parsed > FK.CURRENT_YEAR;
            const adoptable = parsed !== null && !isFuture;
            return `<div class="cand-item">
              <span>${SEMANTIC_LABEL[c.semantic] || c.semantic} · <code>${esc(c.raw_key)}: ${esc(c.raw_value)}</code>${isFuture ? "（未来の年のため自動採用不可）" : parsed === null ? "（年として解釈不可）" : ""}</span>
              ${adoptable ? `<button class="btn small" type="button" data-act="ed-adopt-year" data-val="${parsed}" ${busy || readOnly ? "disabled" : ""}>${parsed}年を指定</button>` : ""}
            </div>`;
          })
          .join("")}
      </div>`;
    }

    const yearSec = $("#editorYearSec");
    yearSec.innerHTML = `
      <div class="editor-sec-head">
        <h3>制作年</h3>
        <span class="editor-year-cur">現在: <b>${esc(curYearLabel)}</b></span>
      </div>
      <div class="seg" role="radiogroup" aria-label="制作年の設定">
        ${yearModes
          .map(
            ([m, label]) =>
              `<button type="button" role="radio" data-act="ed-year-mode" data-v="${m}" aria-checked="${E.yearMode === m}" ${busy || readOnly ? "disabled" : ""}>${label}</button>`
          )
          .join("")}
      </div>
      ${
        E.yearMode === "set"
          ? `<div class="year-input-row"><label for="editorYearInput">年 (1000〜9999)</label><input class="year-input" id="editorYearInput" type="number" inputmode="numeric" min="1000" max="9999" step="1" value="${esc(E.yearInput)}" ${busy || readOnly ? "disabled" : ""}></div>`
          : ""
      }
      ${candsHTML}
    `;
    const yi = $("#editorYearInput");
    if (yi) {
      yi.addEventListener("input", () => {
        E.yearInput = yi.value;
        E.error = null;
        E.confirmDiscard = false;
        renderEditorDiffAndFooter();
      });
    }

    // Tag count note & Autocomplete
    const tagSummary = summarizeBulkTags(E.displayed);
    $("#editorTagCountNote").textContent = single ? `${tagSummary.length} / ${FK.MAX_TAGS}件` : `延べ ${tagSummary.length}種類`;
    const addInp = $("#editorTagAddInput");
    const addBtn = $("#editorTagAddBtn");
    if (addInp) addInp.disabled = busy || readOnly || identityBlocked;
    if (addBtn) addBtn.disabled = busy || readOnly || identityBlocked;
    renderEditorAutocomplete();

    // Tag list (with automatic filter & collapse when >12 tags!)
    renderEditorTagList(tagSummary, busy || readOnly || identityBlocked);

    // Details (<details>)
    const suppressedCount = single ? E.displayed[0].manual.suppressed_auto_tags.length : 0;
    $("#editorDetailsSummary").textContent = suppressedCount ? `由来・除外済み (${suppressedCount}件)・詳細` : "由来・除外済み・詳細";
    const suppressedHtml = single
      ? E.displayed[0].manual.suppressed_auto_tags.length
        ? `<div class="chips">${E.displayed[0].manual.suppressed_auto_tags
            .map((t) => `<button class="chip" type="button" data-act="ed-restore-tag" data-val="${esc(t)}" ${busy || readOnly ? "disabled" : ""}>戻す: ${esc(t)}</button>`)
            .join("")}</div>`
        : "なし"
      : "一括編集時は各曲ごとに保持されます";
    const originsHtml = tagSummary.length
      ? `<div class="origin-list">${tagSummary.slice(0, 20).map((item) => `<div class="origin-row"><span>${esc(item.tag.value)}</span><span>${ORIGIN_LABEL[item.tag.origin]}</span></div>`).join("")}${tagSummary.length > 20 ? `<div class="proposal-note">ほか ${tagSummary.length - 20}件…</div>` : ""}</div>`
      : "なし";
    $("#editorDetailsBody").innerHTML = `
      <dl class="tech-dl">
        <dt>除外済み自動タグ</dt><dd>${suppressedHtml}</dd>
        <dt>現在のタグ由来</dt><dd>${originsHtml}</dd>
        <dt>保存リビジョン</dt><dd><code>${esc(E.expectedRevision)}</code></dd>
        <dt>制限と保護</dt><dd>値は128文字まで・制作年以外のタグは128件まで。音源ファイル自体は変更しません。</dd>
      </dl>
    `;

    renderEditorDiffAndFooter();
  }

  function renderEditorTagList(tagSummary, locked) {
    const wrap = $("#editorTagListWrap");
    const single = E.displayed.length === 1;
    const total = tagSummary.length;
    const useSearch = total > 12;

    const addKeys = new Set(E.add.map((v) => FK.asciiFold(v)));
    const remKeys = new Set(E.remove.map((v) => FK.asciiFold(v)));
    const fq = E.tagListFilter.trim().toLowerCase();

    const filtered = tagSummary.filter((item) => {
      if (fq && !item.tag.value.toLowerCase().includes(fq)) return false;
      if (E.tagListScope === "changed") {
        return remKeys.has(FK.asciiFold(item.tag.value)) || addKeys.has(FK.asciiFold(item.tag.value));
      }
      return true;
    });

    const collapsed = useSearch && !fq && E.tagListScope === "all" && !E.tagListExpanded;
    const shown = collapsed ? filtered.slice(0, 12) : filtered;
    const hiddenN = filtered.length - shown.length;

    let barHtml = "";
    if (useSearch) {
      barHtml = `<div class="tag-filter-bar">
        <input id="editorTagFilterInput" type="search" value="${esc(E.tagListFilter)}" placeholder="この曲のタグを絞り込む（${total}件）" aria-label="編集中のタグ一覧を絞り込む">
        <span class="seg" role="radiogroup" aria-label="表示するタグの範囲">
          <button type="button" role="radio" data-act="ed-scope" data-v="all" aria-checked="${E.tagListScope === "all"}">すべて (${total})</button>
          <button type="button" role="radio" data-act="ed-scope" data-v="changed" aria-checked="${E.tagListScope === "changed"}">変更のみ (${E.add.length + E.remove.length})</button>
        </span>
      </div>`;
    }

    let listHtml = "";
    if (!total) {
      listHtml = `<p class="lens-empty">まだタグがありません。上の入力欄から追加できます。</p>`;
    } else if (!shown.length) {
      listHtml = `<p class="lens-empty">条件に一致するタグがありません。</p>`;
    } else if (single) {
      listHtml = `<div class="editor-tags">${shown
        .map((item) => {
          const val = item.tag.value;
          const removing = remKeys.has(FK.asciiFold(val));
          return `<button class="etag${removing ? " is-removing" : ""}" type="button" data-act="ed-toggle-rm" data-val="${esc(val)}" aria-pressed="${removing}" aria-label="${removing ? `${esc(val)}の削除を取り消す` : `${esc(val)}を削除`}" ${locked ? "disabled" : ""}>
            <span class="etag-name">${esc(val)}</span>
            <span aria-hidden="true">${removing ? "戻す" : "×"}</span>
          </button>`;
        })
        .join("")}</div>`;
    } else {
      const nTotal = E.displayed.length;
      listHtml = `<div class="bulk-tags">${shown
        .map((item) => {
          const val = item.tag.value;
          const k = FK.asciiFold(val);
          const adding = addKeys.has(k);
          const removing = remKeys.has(k);
          const common = item.count === nTotal;
          return `<div class="bulk-row${removing ? " is-removing" : ""}${adding ? " is-adding" : ""}">
            <div class="bulk-meta">
              <span class="bulk-name">${esc(val)}</span>
              <span class="bulk-count">${common ? `${nTotal}曲すべて` : `${item.count}/${nTotal}曲（混在）`}</span>
            </div>
            <div class="bulk-acts">
              ${!common ? `<button class="btn small" type="button" data-act="ed-bulk-add" data-val="${esc(val)}" aria-pressed="${adding}" ${locked ? "disabled" : ""}>${adding ? "✓ 全曲に追加（戻す）" : "全曲に追加"}</button>` : ""}
              <button class="btn small" type="button" data-act="ed-toggle-rm" data-val="${esc(val)}" aria-pressed="${removing}" ${locked ? "disabled" : ""}>${removing ? "戻す" : "全曲から外す"}</button>
            </div>
          </div>`;
        })
        .join("")}</div>`;
    }

    const moreHtml =
      hiddenN > 0
        ? `<div><button class="btn small" type="button" data-act="ed-expand-tags">さらに表示（残り ${hiddenN}件）</button></div>`
        : "";

    const prevFilterFocus = document.activeElement?.id === "editorTagFilterInput";
    const selStart = prevFilterFocus ? document.activeElement.selectionStart : null;
    wrap.innerHTML = barHtml + listHtml + moreHtml;
    const fi = $("#editorTagFilterInput");
    if (fi) {
      fi.addEventListener("input", () => {
        E.tagListFilter = fi.value;
        renderEditorTagList(summarizeBulkTags(E.displayed), locked);
      });
      if (prevFilterFocus) {
        fi.focus();
        if (selStart !== null) fi.setSelectionRange(selStart, selStart);
      }
    }
  }

  function renderEditorDiffAndFooter() {
    if (!E) return;
    const single = E.displayed.length === 1;
    const yearChanged = single
      ? E.yearMode !== E.initialYearMode || (E.yearMode === "set" && Number(E.yearInput) !== E.initialYearValue)
      : E.yearMode !== "unchanged";

    const diffParts = [];
    if (yearChanged) {
      const yLabel = E.yearMode === "set" ? `${E.yearInput || "?"}年(指定)` : E.yearMode === "auto" ? "自動" : "未設定固定";
      diffParts.push(`制作年 → ${yLabel}`);
    }
    if (E.add.length) diffParts.push(`＋${E.add.length}件追加`);
    if (E.remove.length) diffParts.push(`−${E.remove.length}件除外`);

    const removingEmbedded = E.remove.some((val) => {
      const k = FK.asciiFold(val);
      return E.displayed.some((st) => st.effective.some((t) => t.kind === "tag" && FK.asciiFold(t.value) === k && t.origin !== "manual"));
    });

    const diffEl = $("#editorDiffStrip");
    if (diffParts.length) {
      diffEl.innerHTML = `<div class="diff-strip">
        <div class="diff-summary">保存内容: ${esc(diffParts.join(" · "))}</div>
        ${
          E.add.length
            ? `<div class="diff-pills">${E.add
                .map((t, idx) => `<button class="proof-add" type="button" data-act="ed-undo-add" data-idx="${idx}" aria-label="追加予定の${esc(t)}を取り消す">＋ ${esc(t)} ×</button>`)
                .join("")}</div>`
            : ""
        }
        ${removingEmbedded ? `<p class="proposal-note">ファイル由来のタグはプレイヤー内でのみ除外され、再スキャン時も抑止されます（音源ファイルは変更しません）。</p>` : ""}
      </div>`;
    } else {
      diffEl.innerHTML = "";
    }

    renderEditorFooter();
  }

  function renderEditorFooter() {
    if (!E) return;
    const readOnly = !snapshot.ready;
    const busy = E.saving || E.reloading;
    const identityBlocked = E.error === "identity_changed" || E.error === "identity_unavailable";

    const errMessages = {
      invalid_input: "入力値を確認してください（年は1000〜9999、タグは128文字・128件以内）。",
      stale_revision: "ほかの操作でタグが更新されました。下書きはそのまま保持しています。「最新を再読込」を押して確認後、保存してください。",
      identity_changed: "曲ファイルの内容が変わったため、この下書きを別の曲へ保存することはできません。「閉じる」で閉じて開き直してください。",
      identity_unavailable: "曲の識別値が未確定のため保存できません。",
      store_read_only: "タグ保存先が読み取り専用のため保存できません。",
      persist_failed: "保存に失敗しました。下書きはそのまま残っています。もう一度お試しください。",
      busy: "ほかの保存処理が進行中です。少し待ってから再度保存してください。",
    };

    const foot = $("#editorFoot");
    foot.innerHTML = `
      ${E.error ? `<div class="editor-alert" role="alert"><span>${esc(errMessages[E.error] || E.error)}</span></div>` : ""}
      ${E.reloaded ? `<div class="editor-status" role="status"><span>最新のタグ情報を読み込みました。内容を確認して「保存」を押せます。</span></div>` : ""}
      ${
        E.confirmDiscard
          ? `<div class="discard-bar" role="alert">
              <span>未保存の変更を破棄しますか？</span>
              <span style="display:flex;gap:6px">
                <button class="btn small" id="editorDiscardStay" type="button" data-act="ed-stay">編集に戻る</button>
                <button class="btn small danger" type="button" data-act="ed-discard">破棄して閉じる</button>
              </span>
            </div>`
          : ""
      }
      <div class="editor-foot-row">
        ${E.error && !identityBlocked ? `<button class="btn" type="button" data-act="ed-reload" ${busy ? "disabled" : ""}>${E.reloading ? "再読込中…" : "最新を再読込"}</button>` : ""}
        <button class="btn" type="button" data-act="ed-close" ${busy ? "disabled" : ""}>${identityBlocked ? "閉じる" : "キャンセル"}</button>
        <button class="btn primary" type="submit" id="editorSaveBtn" ${busy || readOnly || identityBlocked ? "disabled" : ""}>${E.saving ? "保存中…" : "保存"}</button>
      </div>
    `;
  }

  async function saveEditor() {
    if (!E || E.saving || E.reloading || !snapshot.ready || E.error === "identity_changed") return;
    E.error = null;
    E.reloaded = false;
    E.confirmDiscard = false;

    const single = E.displayed.length === 1;
    let yearChange;
    if (E.yearMode === "set") {
      const y = Number(E.yearInput);
      if (!Number.isInteger(y) || y < 1000 || y > 9999) {
        E.error = "invalid_input";
        updateEditorDynamicParts();
        return;
      }
      if (!single || E.initialYearMode !== "set" || y !== E.initialYearValue) {
        yearChange = { mode: "set", value: y };
      }
    } else if (E.yearMode !== "unchanged" && (!single || E.yearMode !== E.initialYearMode)) {
      yearChange = { mode: E.yearMode };
    }

    const pendingAdditions = [...E.add];
    if (E.input.trim()) {
      const norm = FK.normalizeTag(E.input);
      if (!norm.ok) {
        E.error = "invalid_input";
        updateEditorDynamicParts();
        return;
      }
      pendingAdditions.push(norm.value);
    }

    const patch = {};
    if (yearChange) patch.year_change = yearChange;
    if (pendingAdditions.length) patch.add = pendingAdditions;
    if (E.remove.length) patch.remove = [...E.remove];

    E.saving = true;
    renderEditorFooter();
    try {
      const res = tagService.updateTrackTags({
        targets: E.targets,
        expected_revision: E.expectedRevision,
        patch,
      });
      refreshSnapshot();
      const opener = E.opener;
      E = null;
      const dlg = $("#tagEditorDialog");
      if (dlg.open) dlg.close();
      compute();
      render();
      toast(res.changed ? (res.changed === 1 ? "タグを保存しました" : `${res.changed}曲のタグを保存しました`) : "タグは変更されませんでした");
      if (opener && opener.isConnected) opener.focus({ preventScroll: true });
    } catch (err) {
      E.saving = false;
      E.error = String(err?.code || "persist_failed");
      updateEditorDynamicParts();
    }
  }

  function reloadEditor() {
    if (!E || E.saving || E.reloading) return;
    E.reloading = true;
    E.reloaded = false;
    renderEditorFooter();
    try {
      refreshSnapshot();
      const allMatch =
        snapshot.ready &&
        E.targets.every((t) => snapshot.tracks[t.path]?.content_hash === t.expected_hash);
      if (!allMatch) {
        E.error = snapshot.ready ? "identity_changed" : "store_read_only";
        E.reloading = false;
        updateEditorDynamicParts();
        return;
      }
      E.displayed = E.targets.map((t) => JSON.parse(JSON.stringify(snapshot.tracks[t.path])));
      E.expectedRevision = snapshot.revision;
      E.error = null;
      E.reloaded = true;
      E.reloading = false;
      // Draft (yearMode, yearInput, add, remove, input) is strictly preserved!
      updateEditorDynamicParts();
    } catch {
      E.reloading = false;
      E.error = "persist_failed";
      updateEditorDynamicParts();
    }
  }

  // ---- Now Playing Bar ----------------------------------------------------
  function renderNow() {
    const s = nowPlaying;
    const next = byId.get(L.queue[0].id);
    $("#now").innerHTML = `
      <span class="now-eq row-mark" aria-hidden="true"><span class="eq"><i></i><i></i><i></i></span></span>
      <div class="now-main">
        <div class="now-line"><span class="now-title">${esc(s.title)}</span><span class="now-artist">${esc(s.artist)}</span></div>
        <div class="now-line"><div class="now-bar"><i></i></div><span class="now-src">再生元 <b>再生待ち</b>　次 ${esc(next.title)}</span></div>
      </div>
      <div class="now-ctl"><button type="button" aria-label="一時停止" title="一時停止">${ICON.pause}</button><button type="button" aria-label="次の曲へ" title="次の曲へ">${ICON.next}</button></div>`;
  }

  function render() {
    app.classList.toggle("lens-open", S.lens);
    renderQuery();
    renderLens();
    renderResults();
    renderDock();
    renderDetailDrawer();
    app.classList.toggle("dock-open", S.dockOpen);
    $("#scrim").hidden = !S.dockOpen;
  }

  function update() {
    compute();
    render();
  }

  // ---- Toast & Animation --------------------------------------------------
  let toastTimer;
  function toast(msg, actLabel, actFn) {
    const t = $("#toast");
    t.innerHTML = `<span>${esc(msg)}</span>${actLabel ? `<button type="button">${esc(actLabel)}</button>` : ""}`;
    t.hidden = false;
    if (actFn) {
      t.querySelector("button").onclick = () => {
        actFn();
        t.hidden = true;
      };
    }
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      t.hidden = true;
    }, 6000);
  }

  function fly(from) {
    if (!from || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const to = window.innerWidth < 1100 ? $(".dest-chip") : $("#dockName");
    if (!to) return;
    const a = from.getBoundingClientRect();
    const b = to.getBoundingClientRect();
    const f = $("#flyer");
    f.animate(
      [
        { opacity: 1, transform: `translate(${a.left + a.width / 2 - 7}px, ${a.top + a.height / 2 - 7}px) scale(1)` },
        { opacity: 1, transform: `translate(${(a.left + b.left) / 2}px, ${Math.min(a.top, b.top) - 60}px) scale(1.3)`, offset: 0.45 },
        { opacity: 0, transform: `translate(${b.left + 10}px, ${b.top + b.height / 2 - 7}px) scale(.6)` },
      ],
      { duration: 480, easing: "cubic-bezier(.3,.7,.4,1)" }
    );
  }

  // ---- Search Input Handlers ----------------------------------------------
  function onSearchInput(e) {
    const val = e.target.value;
    S.input = val;
    S.lens = true;
    S.lensMode = "browse";
    S.sugIndex = 0;
    S.suggLimit = 10;
    compute();
    renderQuery();
    renderLens();
  }

  function onSearchKeydown(e) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeLens(true);
      return;
    }
    if (!S.lens || S.lensMode !== "browse" || !sugg.out.length) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      S.sugIndex = (S.sugIndex + 1) % sugg.out.length;
      renderLens();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      S.sugIndex = (S.sugIndex - 1 + sugg.out.length) % sugg.out.length;
      renderLens();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const o = sugg.out[S.sugIndex];
      if (o) {
        addCondition(o.kind, o.key, o.value);
        focusSearchInput();
      }
    }
  }

  function focusSearchInput() {
    const inp = isNarrow() && S.lens ? $("#lensInput") : $("#finderInput");
    inp?.focus();
  }

  function closeLens(restoreFocus = false) {
    S.lens = false;
    S.input = "";
    if (restoreFocus) suppressFocusOpen = true;
    update();
    if (restoreFocus) {
      $("#finderInput")?.focus();
      setTimeout(() => {
        suppressFocusOpen = false;
      }, 60);
    }
  }

  // ---- Event Delegation ---------------------------------------------------
  const fi = $("#finderInput");
  fi.addEventListener("focus", () => {
    if (suppressFocusOpen) return;
    if (!S.lens) {
      S.lens = true;
      S.lensMode = "browse";
      compute();
      render();
      if (isNarrow()) setTimeout(() => $("#lensInput")?.focus(), 10);
    }
  });
  fi.addEventListener("click", () => {
    if (!S.lens) {
      S.lens = true;
      S.lensMode = "browse";
      compute();
      render();
      if (isNarrow()) setTimeout(() => $("#lensInput")?.focus(), 10);
    }
  });
  fi.addEventListener("input", onSearchInput);
  fi.addEventListener("keydown", onSearchKeydown);

  document.addEventListener("click", (e) => {
    if (!e.target.closest(".menu-wrap")) {
      $("#moreMenu").hidden = true;
      $("#moreBtn").setAttribute("aria-expanded", "false");
      if (S.rbMenu) {
        S.rbMenu = false;
        renderResults();
      }
    }
    if (S.lens && !isNarrow() && !e.target.closest("#queryWrap") && !e.target.closest("#demo")) {
      closeLens(false);
    }

    const t = e.target.closest("[data-act]");
    if (!t || t.tagName === "SELECT") return;
    const id = Number(t.dataset.id);

    switch (t.dataset.act) {
      case "noop-tab":
        e.preventDefault();
        toast("この試作の対象はライブラリ検索・曲詳細・タグ編集です");
        break;
      case "open-manage":
        S.lens = true;
        S.lensMode = "manage";
        S.input = "";
        update();
        break;
      case "close-lens":
        closeLens(true);
        break;
      case "pick-sugg":
        addCondition(t.dataset.kind, t.dataset.key, t.dataset.val);
        focusSearchInput();
        break;
      case "more-sugg":
        S.suggLimit += 15;
        compute();
        renderLens();
        break;
      case "pick-year":
        addCondition("year", FK.yearKey(t.dataset.val), t.dataset.val, { toggleIfPresent: true, silent: true });
        break;
      case "pick-tag":
        addCondition("tag", t.dataset.key, t.dataset.val, { toggleIfPresent: true, silent: true });
        break;
      case "toggle-unset":
        pushUndo("年未設定条件切替");
        S.yearUnset = !S.yearUnset;
        update();
        break;
      case "preset-3and":
        pushUndo("組み合わせ適用");
        S.clauses = [
          { id: uid++, kind: "year", key: "year:2015", value: "2015", on: true },
          { id: uid++, kind: "tag", key: "tag:日本人トラックメーカー", value: "日本人トラックメーカー", on: true },
          { id: uid++, kind: "tag", key: "tag:アニソンremix", value: "アニソンremix", on: true },
        ];
        S.mode = "all";
        S.yearUnset = false;
        closeLens(false);
        break;
      case "preset-pop":
        pushUndo("組み合わせ適用");
        S.clauses = [
          { id: uid++, kind: "tag", key: "tag:pop", value: "Pop", on: true },
          { id: uid++, kind: "year", key: "year:2019", value: "2019", on: true },
        ];
        S.mode = "all";
        S.yearUnset = false;
        closeLens(false);
        break;
      case "set-mode":
        pushUndo("一致方法切替");
        S.mode = t.dataset.v;
        update();
        break;
      case "toggle-clause": {
        const c = S.clauses.find((x) => x.id === id);
        if (c) {
          c.on = !c.on;
          update();
        }
        break;
      }
      case "resume-all":
        S.clauses.forEach((c) => (c.on = true));
        update();
        break;
      case "rm-clause":
        removeClause(id);
        break;
      case "undo-query":
        undoQuery();
        break;
      case "clear-all":
        clearAllConditions();
        break;
      case "retry":
        S.sim = "ok";
        update();
        toast("タグ索引を再読込しました");
        break;
      case "open-detail": {
        const same = S.open === id && !t.closest(".twin");
        S.open = same ? null : id;
        S.active = id;
        S.detailTagFilter = "";
        S.detailTagsExpanded = false;
        if (!same) S.detailTechOpen = false;
        renderResults();
        renderDetailDrawer();
        break;
      }
      case "close-detail": {
        const prevOpen = S.open;
        S.open = null;
        renderResults();
        renderDetailDrawer();
        if (prevOpen !== null) {
          $(`.row[data-id="${prevOpen}"] .row-main`)?.focus({ preventScroll: true });
        }
        break;
      }
      case "toggle-detail-tag":
        addCondition("tag", t.dataset.key, t.dataset.val, { toggleIfPresent: true });
        break;
      case "expand-detail-tags":
        S.detailTagsExpanded = true;
        renderDetailDrawer();
        break;
      case "copy-path":
        if (navigator.clipboard?.writeText) navigator.clipboard.writeText(t.dataset.path).catch(() => {});
        toast(`パスをコピーしました: ${t.dataset.path}`);
        break;
      case "add":
        if (t.getAttribute("aria-disabled") === "true") {
          toast("ファイルが見つからないか、追加対象外の曲です");
          break;
        }
        addTo(S.dest, [id], t);
        break;
      case "fav":
        addTo("fav", [id], t);
        break;
      case "dest-list":
        S.destList = !S.destList;
        renderDock();
        break;
      case "dest":
        S.dest = t.dataset.id;
        S.dockOpen = false;
        S.destList = false;
        S.lastAdded = null;
        render();
        toast(`追加先を「${playlists.find((p) => p.id === S.dest).name}」に変更しました`);
        break;
      case "open-dock":
        S.dockOpen = true;
        render();
        break;
      case "close-dock":
        S.dockOpen = false;
        render();
        break;
      case "rb-menu":
        S.rbMenu = !S.rbMenu;
        renderResults();
        break;
      case "sort-to":
        S.sort = t.dataset.v;
        S.rbMenu = false;
        update();
        break;
      case "sel-start":
        S.selectMode = true;
        S.rbMenu = false;
        S.selected.clear();
        renderResults();
        break;
      case "sel-end":
        S.selectMode = false;
        S.selected.clear();
        renderResults();
        break;
      case "sel":
        S.selected.has(id) ? S.selected.delete(id) : S.selected.add(id);
        renderResults();
        break;
      case "sel-all":
        (S.sim === "error" ? lastGood : result).slice(0, S.limit).forEach((s) => S.selected.add(s.id));
        renderResults();
        break;
      case "add-sel": {
        const visibleIds = new Set((S.sim === "error" ? lastGood : result).map((s) => s.id));
        const ids = [...S.selected].filter((x) => visibleIds.has(x));
        addTo(S.dest, ids, t);
        S.selected.clear();
        S.selectMode = false;
        renderResults();
        break;
      }
      case "open-editor-single": {
        const s = byId.get(id);
        if (s) openEditor([s], { opener: t, focusYear: t.dataset.focusYear === "1" });
        break;
      }
      case "edit-selected": {
        const list = S.sim === "error" ? lastGood : result;
        const visibleIds = new Set(list.map((s) => s.id));
        const visibleTargets = list.filter((s) => S.selected.has(s.id));
        const hiddenCount = [...S.selected].filter((x) => !visibleIds.has(x)).length;
        openEditor(visibleTargets, { opener: t, hiddenSelectedCount: hiddenCount });
        break;
      }
      // Editor actions
      case "ed-close":
        closeEditor(false);
        break;
      case "ed-stay":
        E.confirmDiscard = false;
        renderEditorFooter();
        break;
      case "ed-discard":
        closeEditor(true);
        break;
      case "ed-year-mode":
        E.yearMode = t.dataset.v;
        E.error = null;
        E.confirmDiscard = false;
        updateEditorDynamicParts();
        if (E.yearMode === "set") $("#editorYearInput")?.focus();
        break;
      case "ed-adopt-year":
        E.yearMode = "set";
        E.yearInput = t.dataset.val;
        E.error = null;
        E.confirmDiscard = false;
        updateEditorDynamicParts();
        break;
      case "ed-add-tag":
        addTagFromInput();
        break;
      case "ed-pick-ac":
        addTagValue(t.dataset.val);
        break;
      case "ed-restore-tag":
        addTagValue(t.dataset.val);
        break;
      case "ed-undo-add":
        E.add.splice(Number(t.dataset.idx), 1);
        E.confirmDiscard = false;
        updateEditorDynamicParts();
        break;
      case "ed-toggle-rm":
        toggleRemoveTag(t.dataset.val);
        break;
      case "ed-bulk-add": {
        const val = t.dataset.val;
        const k = FK.asciiFold(val);
        E.remove = E.remove.filter((x) => FK.asciiFold(x) !== k);
        if (E.add.some((x) => FK.asciiFold(x) === k)) {
          E.add = E.add.filter((x) => FK.asciiFold(x) !== k);
        } else {
          E.add.push(val);
        }
        E.confirmDiscard = false;
        updateEditorDynamicParts();
        break;
      }
      case "ed-scope":
        E.tagListScope = t.dataset.v;
        renderEditorTagList(summarizeBulkTags(E.displayed), E.saving || E.reloading || !snapshot.ready);
        break;
      case "ed-expand-tags":
        E.tagListExpanded = true;
        renderEditorTagList(summarizeBulkTags(E.displayed), E.saving || E.reloading || !snapshot.ready);
        break;
      case "ed-reload":
        reloadEditor();
        break;
    }
  });

  document.addEventListener("change", (e) => {
    if (e.target.id === "sortSel") {
      S.sort = e.target.value;
      update();
    }
  });

  // Top menu
  $("#moreBtn").addEventListener("click", (e) => {
    e.stopPropagation();
    const m = $("#moreMenu");
    m.hidden = !m.hidden;
    $("#moreBtn").setAttribute("aria-expanded", String(!m.hidden));
  });
  $("#themeBtn").addEventListener("click", () => {
    const cur = document.documentElement.dataset.theme || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
    document.documentElement.dataset.theme = cur === "dark" ? "light" : "dark";
    $("#moreMenu").hidden = true;
  });
  $("#simScanBtn").addEventListener("click", () => {
    tagService.bumpExternalRevision(songs[0].path, "外部更新タグ");
    refreshSnapshot();
    if (E) updateEditorDynamicParts();
    compute();
    render();
    $("#moreMenu").hidden = true;
    toast("バックグラウンドのタグ更新を再現しました");
  });
  $("#simReadOnlyBtn").addEventListener("click", () => {
    tagService.storeStatus = tagService.storeStatus === "ready" ? "unsupported_schema" : "ready";
    refreshSnapshot();
    if (E) updateEditorDynamicParts();
    render();
    $("#moreMenu").hidden = true;
    toast(`タグ保存先: ${tagService.storeStatus}`);
  });

  // Tag Editor modal keyboard trap & Ctrl+Enter & Escape
  const dlg = $("#tagEditorDialog");
  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    closeEditor(false);
  });
  dlg.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      void saveEditor();
      return;
    }
    if (e.key === "Tab") {
      const focusables = [...dlg.querySelectorAll("input:enabled, button:enabled, summary")].filter(
        (el) => el.getClientRects().length > 0
      );
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (!first || !last) return;
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  });

  // Global keyboard shortcuts
  document.addEventListener("keydown", (e) => {
    if (dlg.open) return;
    if (e.key === "/" && !e.target.closest("input, textarea, select")) {
      e.preventDefault();
      S.lens = true;
      S.lensMode = "browse";
      render();
      focusSearchInput();
    } else if (e.key === "Escape") {
      if (S.lens) {
        closeLens(true);
      } else if (S.open !== null) {
        const prev = S.open;
        S.open = null;
        renderResults();
        renderDetailDrawer();
        $(`.row[data-id="${prev}"] .row-main`)?.focus({ preventScroll: true });
      } else if (S.dockOpen) {
        S.dockOpen = false;
        render();
      }
    }
  });

  // Infinite scroll & Resize
  new IntersectionObserver(
    (entries) => {
      if (entries[0].isIntersecting && result.length > S.limit && S.sim !== "loading") {
        S.limit += 60;
        renderResults();
      }
    },
    { root: $("#results") }
  ).observe($("#sentinel"));

  window.addEventListener("resize", () => {
    renderQuery();
  });

  // ---- Demo Scenarios (for deterministic inspection & testing) -----------
  const C = (kind, key, value, on = true) => ({ id: uid++, kind, key, value, on });
  const SCN = {
    base() {},
    "search-basic"() {
      S.lens = true;
      S.lensMode = "browse";
    },
    "search-disambig"() {
      S.lens = true;
      S.lensMode = "browse";
      S.input = "2015";
    },
    "search-pop"() {
      S.lens = true;
      S.lensMode = "browse";
      S.input = "Pop";
    },
    "search-3and"() {
      S.clauses = [
        C("year", "year:2015", "2015"),
        C("tag", "tag:日本人トラックメーカー", "日本人トラックメーカー"),
        C("tag", "tag:アニソンremix", "アニソンremix"),
      ];
    },
    "search-9cond"() {
      S.clauses = [
        C("year", "year:2015", "2015"),
        C("tag", "tag:日本人トラックメーカー", "日本人トラックメーカー"),
        C("tag", "tag:アニソンremix", "アニソンremix"),
        C("tag", "tag:原曲がとても長いタイトルのアニメーション作品・第二期オープニング主題歌シリーズ", "原曲がとても長いタイトルのアニメーション作品・第二期オープニング主題歌シリーズ", false),
        C("tag", "tag:funkot", "Funkot"),
        C("tag", "tag:コール入り", "コール入り"),
        C("tag", "tag:多幸感", "多幸感", false),
        C("text", "text:シグナル", "シグナル"),
        C("tag", "tag:2015夏頒布", "2015夏頒布", false),
      ];
      S.lens = true;
      S.lensMode = "manage";
    },
    "search-zero"() {
      S.clauses = [
        C("year", "year:2015", "2015"),
        C("year", "year:2016", "2016"),
        C("tag", "tag:日本人トラックメーカー", "日本人トラックメーカー"),
      ];
    },
    "year-unset"() {
      S.yearUnset = true;
    },
    detail() {
      SCN["search-3and"]();
      S.open = songs[0].id; // 放課後シグナル FLAC (with identical copy + MP3 twin)
      S.active = songs[0].id;
    },
    "detail-tech"() {
      SCN.detail();
      S.detailTechOpen = true;
    },
    "detail-many"() {
      SCN["search-3and"]();
      S.open = songs[4].id; // ノンストップ銀河メガミックス2015 (114 tags!)
      S.active = songs[4].id;
    },
    "edit-single"() {
      SCN.detail();
      S.after = () => {
        openEditor([songs[0]]);
        E.yearMode = "set";
        E.yearInput = "2016";
        E.add = ["高速180"];
        E.remove = ["コール入り"];
        updateEditorDynamicParts();
      };
    },
    "edit-year-conflict"() {
      SCN["search-3and"]();
      S.open = songs[7].id; // 月面行進曲 (conflict 2015 vs 2014 + original 2012)
      S.after = () => openEditor([songs[7]], { focusYear: true });
    },
    "edit-many"() {
      SCN["detail-many"]();
      S.after = () => openEditor([songs[4]]);
    },
    "edit-bulk"() {
      SCN["search-3and"]();
      S.selectMode = true;
      // Select 放課後シグナル FLAC (#0), copy (#1), MP3 (#2), PLUS hidden track ネオン・リバイバル2015 (#8)!
      S.selected = new Set([songs[0].id, songs[1].id, songs[2].id, songs[8].id]);
      S.after = () => openEditor([songs[0], songs[1], songs[2]], { hiddenSelectedCount: 1 });
    },
    "edit-conflict"() {
      SCN.detail();
      S.after = () => {
        openEditor([songs[0]]);
        E.add = ["再読込待ちタグ"];
        tagService.bumpExternalRevision(songs[0].path, "別画面からの更新");
        refreshSnapshot();
        E.error = "stale_revision";
        updateEditorDynamicParts();
      };
    },
    "edit-identity"() {
      SCN.detail();
      S.after = () => {
        openEditor([songs[0]]);
        E.add = ["別曲適用禁止タグ"];
        tagService.simulateIdentityChange(songs[0].path);
        E.error = "identity_changed";
        updateEditorDynamicParts();
      };
    },
    "edit-readonly"() {
      SCN.detail();
      tagService.storeStatus = "unsupported_schema";
      refreshSnapshot();
      S.after = () => openEditor([songs[0]]);
    },
    "edit-fail"() {
      SCN.detail();
      S.after = () => {
        openEditor([songs[0]]);
        E.add = ["保存失敗下書きタグ"];
        E.error = "persist_failed";
        updateEditorDynamicParts();
      };
    },
    loading() {
      SCN["search-3and"]();
      S.sim = "loading";
    },
    error() {
      SCN["search-3and"]();
      compute();
      lastGood = result;
      S.sim = "error";
    },
  };

  function scenario(name) {
    // Reset any simulated error/store overrides cleanly
    tagService.storeStatus = "ready";
    tagService.nextFailure = null;
    tagService.restoreIdentity(songs[0].path, "hash-signal-flac-001");
    refreshSnapshot();
    const dlgEl = $("#tagEditorDialog");
    if (dlgEl.open) dlgEl.close();
    E = null;

    Object.assign(S, {
      clauses: [],
      mode: "all",
      yearUnset: false,
      input: "",
      lens: false,
      lensMode: "browse",
      sugIndex: 0,
      suggLimit: 10,
      sim: "ok",
      open: null,
      active: null,
      detailTechOpen: false,
      detailTagFilter: "",
      detailTagsExpanded: false,
      selectMode: false,
      dockOpen: false,
      limit: 60,
      dest: "queue",
      lastAdded: null,
      destList: false,
      rbMenu: false,
      undoStack: [],
      after: null,
    });
    S.selected = new Set();

    (SCN[name] || SCN.base)();
    compute();
    if (S.sim === "ok") lastGood = result;
    render();
    if (S.after) {
      const fn = S.after;
      S.after = null;
      fn();
    }
    document.querySelectorAll("#demo button").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.scn === name));
    });
  }

  $("#demo").addEventListener("click", (e) => {
    const b = e.target.closest("[data-scn]");
    if (b) {
      scenario(b.dataset.scn);
      history.replaceState(null, "", "#" + b.dataset.scn);
    }
  });

  const params = new URLSearchParams(location.search);
  if (params.has("capture")) document.body.classList.add("capture");
  if (params.get("theme")) document.documentElement.dataset.theme = params.get("theme");
  if (params.get("input")) document.documentElement.dataset.input = params.get("input");

  renderNow();
  scenario(params.get("s") || location.hash.slice(1) || "base");
  if (document.fonts) document.fonts.ready.then(() => renderQuery());

  window.FKP = {
    S,
    get E() {
      return E;
    },
    get snapshot() {
      return snapshot;
    },
    get tagIndex() {
      return tagIndex;
    },
    get result() {
      return result;
    },
    tagService,
    scenario,
    update,
    render,
    openEditor,
    closeEditor,
    saveEditor,
  };
})();

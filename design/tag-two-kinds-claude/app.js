/* Two-Kind Liner — #198 prototype for search conditions, track details and tag editing.
   Throwaway: plain DOM, no framework. Data is synthetic (data.js); saving goes to the
   in-page stand-in (service.js) with the request shape of update_track_tags. */
(function () {
  const D = window.FKDATA, S = window.FKSERVICE, F = D.featured;
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  const dur = (s) => (s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}` : `${Math.floor(s / 60)}`) + `:${String(s % 60).padStart(2, "0")}`;
  const num = (n) => n.toLocaleString("ja-JP");
  const norm = (s) => s.normalize("NFKC").toLowerCase().replace(/[\s\-_・]/g, "");
  const keyKind = (k) => (k.startsWith("year:") ? "year" : "tag");
  const keyVal = (k) => k.slice(k.indexOf(":") + 1);
  const label = (k) => (keyKind(k) === "year" ? `${keyVal(k)}年` : `「${keyVal(k)}」`);
  const spoken = (k) => (keyKind(k) === "year" ? `制作年 ${keyVal(k)}` : `タグ ${keyVal(k)}`);
  const FMT = { mp3: "MP3", flac: "FLAC", m4a: "M4A", ogg: "Ogg", wav: "WAV" };
  const SEM = { recording: "録音日", generic: "日付", release: "発売日", original: "元の発売日" };
  const narrow = () => matchMedia("(max-width: 760px)").matches;

  // ---------- state ----------
  const st = {
    text: "", keys: [], mode: "all", yearUnset: false, proposal: false,
    suggest: { open: false, items: [], active: 0, expanded: false },
    sheet: false, sheetFocus: null,
    open: null, edit: null, tech: false, tagsAll: false, tagFilter: "",
    selecting: false, selected: new Set(), pinned: new Set(), limit: 60,
    undo: null,
  };

  // ---------- index (what the current tag-filter.ts builds) ----------
  let idx;
  function rebuild() {
    const keySets = new Array(D.tracks.length), states = new Array(D.tracks.length);
    const byKey = new Map();
    let pending = 0;
    for (const r of D.tracks) {
      const s = S.stateForRow(r);
      states[r.id] = s;
      const ks = new Set();
      if (s) for (const t of s.effective) {
        ks.add(t.key);
        let e = byKey.get(t.key);
        if (!e) byKey.set(t.key, (e = { key: t.key, kind: t.kind, value: t.value, count: 0 }));
        e.count++;
      }
      keySets[r.id] = ks;
      if (s && s.metadata_status === "pending" && !s.effective.some((t) => t.kind === "year")) pending++;
    }
    const tags = [...byKey.values()].filter((e) => e.kind === "tag");
    const years = [...byKey.values()].filter((e) => e.kind === "year").sort((a, b) => b.value - a.value);
    idx = { keySets, states, byKey, tags, years, pending };
    // same name, different file (MP3/FLAC) and identical copies (one hash, several paths)
    const byName = new Map(), byHash = new Map();
    for (const r of D.tracks) {
      const n = `${r.title}|${r.version}|${r.artist}`;
      (byName.get(n) || byName.set(n, []).get(n)).push(r);
      if (r.content_hash) (byHash.get(r.content_hash) || byHash.set(r.content_hash, []).get(r.content_hash)).push(r);
    }
    idx.sameName = byName; idx.byHash = byHash;
  }

  function unsetOk(id) {
    const s = idx.states[id];
    if (!s || s.effective.some((t) => t.kind === "year")) return false;
    return s.manual.year.mode === "unset" || s.metadata_status !== "pending";
  }
  function matchConds(id, keys, mode, yearUnset) {
    const ks = idx.keySets[id];
    let ok;
    if (st.proposal) {
      const ys = keys.filter((k) => keyKind(k) === "year"), ts = keys.filter((k) => keyKind(k) === "tag");
      ok = (!ys.length || ys.some((k) => ks.has(k))) && (!ts.length || (mode === "all" ? ts.every((k) => ks.has(k)) : ts.some((k) => ks.has(k))));
    } else ok = !keys.length || (mode === "all" ? keys.every((k) => ks.has(k)) : keys.some((k) => ks.has(k)));
    return ok && (!yearUnset || unsetOk(id));
  }
  const textOk = (r, q) => !q || r.title.toLowerCase().includes(q) || r.artist.toLowerCase().includes(q);
  function count(keys = st.keys, mode = st.mode, yearUnset = st.yearUnset, text = st.text) {
    const q = text.trim().toLowerCase();
    let n = 0;
    for (const r of D.tracks) if (textOk(r, q) && matchConds(r.id, keys, mode, yearUnset)) n++;
    return n;
  }
  function results() {
    const q = st.text.trim().toLowerCase();
    return D.tracks.filter((r) => st.pinned.has(r.id) || (textOk(r, q) && matchConds(r.id, st.keys, st.mode, st.yearUnset)));
  }
  const condCount = () => st.keys.length + (st.yearUnset ? 1 : 0);
  const years = () => st.keys.filter((k) => keyKind(k) === "year");

  // ---------- conditions ----------
  function setConds(fn) {
    fn();
    st.pinned.clear();
    st.limit = 60;
    render();
  }
  function addKey(k) {
    if (st.keys.includes(k)) return;
    setConds(() => st.keys.push(k));
    announce(`${spoken(k)} を条件に加えました。${num(count())}曲`);
  }
  function removeKey(k) {
    setConds(() => (st.keys = st.keys.filter((x) => x !== k)));
    announce(`${spoken(k)} を外しました。${num(count())}曲`);
  }
  function clearAll() {
    const prev = { keys: [...st.keys], mode: st.mode, yearUnset: st.yearUnset };
    setConds(() => { st.keys = []; st.yearUnset = false; st.mode = "all"; st.sheet = false; });
    toast("条件をすべて外しました", "戻す", () => setConds(() => Object.assign(st, prev)));
  }

  // ---------- suggestions ----------
  function lev(a, b) {
    if (Math.abs(a.length - b.length) > 1) return 2;
    const d = Array.from({ length: a.length + 1 }, (_, i) => [i]);
    for (let j = 1; j <= b.length; j++) d[0][j] = j;
    for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++)
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    return d[a.length][b.length];
  }
  function buildSuggest(q) {
    const items = [];
    const t = q.trim();
    if (!t) return items;
    const qn = norm(t);
    if (/^\d{1,4}$/.test(t)) {
      for (const y of idx.years.filter((e) => e.value.startsWith(t)).sort((a, b) => (a.value === t ? -1 : b.value === t ? 1 : b.count - a.count)).slice(0, t.length === 4 ? 1 : 4))
        items.push({ kind: "year", key: y.key, value: y.value, total: y.count });
    }
    if (/^(年|ねん|未設定|みせってい|なし)/.test(t))
      items.push({ kind: "unset", key: "unset", value: "制作年なし" });
    const tagMatches = [];
    for (const e of idx.tags) {
      const n = norm(e.value);
      if (!n.includes(qn)) continue;
      tagMatches.push({ e, rank: n === qn ? 0 : n.startsWith(qn) ? 1 : 2 });
    }
    tagMatches.sort((a, b) => a.rank - b.rank || b.e.count - a.e.count);
    const cap = st.suggest.expanded ? 40 : 6;
    const shown = tagMatches.slice(0, cap).map(({ e }) => ({ kind: "tag", key: e.key, value: e.value, total: e.count }));
    for (const it of shown) {
      const n = norm(it.value);
      const twin = shown.find((o) => o !== it && (norm(o.value) === n || lev(norm(o.value), n) === 1));
      if (twin) it.twin = twin.value;
    }
    items.push(...shown);
    if (tagMatches.length > cap) items.push({ kind: "moretags", value: `ほか ${num(tagMatches.length - cap)} 件のタグ`, rest: tagMatches.length - cap });
    items.push({ kind: "text", value: t, total: count(st.keys, st.mode, st.yearUnset, t) });
    for (const it of items) {
      if (it.kind === "year" || it.kind === "tag") {
        it.has = st.keys.includes(it.key);
        it.after = it.has ? null : count([...st.keys, it.key], st.mode, st.yearUnset, "");
      } else if (it.kind === "unset") {
        it.has = st.yearUnset;
        it.after = count(st.keys, st.mode, true, "");
      }
    }
    return items;
  }
  function renderSuggest() {
    const box = $("suggest"), input = $("q");
    const sg = st.suggest;
    if (!sg.open || !sg.items.length) { box.hidden = true; input.setAttribute("aria-expanded", "false"); input.removeAttribute("aria-activedescendant"); return; }
    const kindWord = { year: "制作年", tag: "タグ", unset: "制作年", text: "文字" };
    const tagN = sg.items.filter((i) => i.kind === "tag").length;
    const hasYear = sg.items.some((i) => i.kind === "year");
    const hasTwinValue = hasYear && sg.items.some((i) => i.kind === "tag" && i.value === sg.items.find((y) => y.kind === "year").value);
    box.innerHTML = (hasTwinValue ? `<p class="sg-hint" id="sgHint">「${esc(sg.items[0].value)}」は<b>制作年</b>と<b>タグの名前</b>の両方にあります。別の条件です。</p>` : "") +
      sg.items.map((it, i) => {
        const id = `sg${i}`;
        const act = i === sg.active ? " is-active" : "";
        if (it.kind === "moretags") return `<div role="option" id="${id}" class="sg sg-more${act}" data-i="${i}" aria-selected="${i === sg.active}">${esc(it.value)}を表示</div>`;
        if (it.kind === "text") return `<div role="option" id="${id}" class="sg sg-text${act}" data-i="${i}" aria-selected="${i === sg.active}"><span class="sg-kind">文字</span><span class="sg-val">曲名・アーティストに「${esc(it.value)}」</span><span class="sg-n">${num(it.total)}曲</span></div>`;
        const val = it.kind === "year" ? `${esc(it.value)}年` : it.kind === "unset" ? "制作年なし" : `<span class="q">「</span>${esc(it.value)}<span class="q">」</span>`;
        const sub = it.kind === "unset" ? `<span class="sg-sub">年が決まっていない曲（読み込み中は含めない）</span>` : it.twin ? `<span class="sg-sub">似た名前：「${esc(it.twin)}」</span>` : "";
        const n = it.has ? `<span class="sg-n is-has">条件にあります</span>` : `<span class="sg-n">${it.total != null ? `${num(it.total)}曲中 ` : ""}<b>加えると ${num(it.after)}曲</b></span>`;
        return `<div role="option" id="${id}" class="sg${act}" data-i="${i}" data-kind="${it.kind}" aria-selected="${i === sg.active}" aria-disabled="${!!it.has}" aria-label="${esc(it.kind === "year" ? `制作年 ${it.value}` : it.kind === "unset" ? "制作年なし" : `タグ ${it.value}`)}、${it.has ? "条件にあります" : `加えると${it.after}曲`}">` +
          `<span class="sg-kind">${kindWord[it.kind]}</span><span class="sg-val">${val}${sub}</span>${n}</div>`;
      }).join("") + (tagN ? "" : "");
    box.hidden = false;
    input.setAttribute("aria-expanded", "true");
    input.setAttribute("aria-activedescendant", `sg${sg.active}`);
    box.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }
  function chooseSuggest(i) {
    const it = st.suggest.items[i];
    if (!it) return;
    if (it.kind === "moretags") { st.suggest.expanded = true; st.suggest.items = buildSuggest($("q").value); st.suggest.active = Math.min(i, st.suggest.items.length - 1); renderSuggest(); return; }
    if (it.kind === "text") { closeSuggest(); return; }
    if (it.has) return;
    $("q").value = ""; st.text = "";
    closeSuggest();
    if (it.kind === "unset") { setConds(() => (st.yearUnset = true)); announce(`制作年なしを加えました。${num(count())}曲`); }
    else addKey(it.key);
    $("q").focus();
  }
  function closeSuggest() { st.suggest = { open: false, items: [], active: 0, expanded: false }; renderSuggest(); }

  // ---------- sentence (condition summary, one line) ----------
  function renderSentence() {
    const box = $("sentence");
    if (!condCount()) { box.hidden = true; box.innerHTML = ""; renderNote(); return; }
    const joiner = st.mode === "all" ? "かつ" : "または";
    const ordered = [...years(), ...(st.yearUnset ? ["unset"] : []), ...st.keys.filter((k) => keyKind(k) === "tag")];
    const parts = ordered.map((k, i) => {
      let j = "";
      if (i > 0) {
        const prevYear = ordered[i - 1] === "unset" || keyKind(ordered[i - 1]) === "year";
        const curYear = k === "unset" || keyKind(k) === "year";
        j = st.proposal && prevYear && curYear ? "か" : joiner;
        j = `<span class="t-join" aria-hidden="true">${j}</span>`;
      }
      const lab = k === "unset" ? "制作年なし" : label(k);
      const sp = k === "unset" ? "制作年なし" : spoken(k);
      return `${j}<span class="term" data-k="${esc(k)}"><button type="button" class="t-btn" data-open="${esc(k)}" aria-label="${esc(sp)}（条件を開く）"><span class="t-label">${esc(lab)}</span></button><button type="button" class="t-x" data-remove="${esc(k)}" aria-label="${esc(sp)} を外す"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12 19 17.6 17.6 19 12 13.4 6.4 19 5 17.6 10.6 12 5 6.4z"/></svg></button></span>`;
    });
    box.innerHTML = `<div class="terms" id="terms" role="group" aria-label="検索条件、${condCount()}件、${st.mode === "all" ? "すべて満たす" : "どれか1つ"}">${parts.join("")}<button type="button" class="t-more" id="tMore" hidden></button></div>` +
      `<button type="button" class="t-logic" id="tLogic" aria-label="条件 ${condCount()}件を開く">条件 ${condCount()}</button>` +
      `<button type="button" class="icon-btn t-clear" id="tClear" aria-label="条件をすべて外す" title="条件をすべて外す"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12 19 17.6 17.6 19 12 13.4 6.4 19 5 17.6 10.6 12 5 6.4z"/></svg></button>`;
    box.hidden = false;
    // bounded to one line: long names shrink with an ellipsis first, then trailing terms fold into
    // "ほか N件". "条件 N" is shown only when nothing folded, since "ほか N件" opens the same sheet.
    const terms = $("terms"), more = $("tMore"), logic = $("tLogic");
    const spans = [...terms.querySelectorAll(".term")];
    let hidden = 0;
    const fits = () => terms.scrollWidth <= terms.clientWidth + 1;
    const hide = (i, h) => { spans[i].hidden = h; const j = spans[i].previousElementSibling; if (j && j.classList.contains("t-join")) j.hidden = h; };
    const setMore = () => { more.hidden = !hidden; more.textContent = `ほか ${hidden}件`; more.setAttribute("aria-label", `ほかの条件 ${hidden}件を開く`); };
    let last = spans.length - 1;
    for (; last > 0 && !fits(); last--) {
      logic.hidden = true;
      hide(last, true); hidden++; setMore();
    }
    // whole terms first; then let one more term show with an ellipsis if it can keep ~6 characters
    if (hidden && last + 1 < spans.length) {
      hide(last + 1, false); spans[last + 1].classList.add("is-squeezed"); hidden--; setMore();
      if (!fits() || spans[last + 1].getBoundingClientRect().width < 100) { hide(last + 1, true); spans[last + 1].classList.remove("is-squeezed"); hidden++; setMore(); }
    }
    if (!fits()) spans[0].classList.add("is-squeezed");
    if (spans.length < 2) logic.hidden = true;
    renderNote();
  }
  function renderNote() {
    const box = $("note");
    const ys = years();
    let html = "";
    if (!st.proposal && st.mode === "all" && (ys.length > 1 || (ys.length && st.yearUnset))) {
      const a = ys.length > 1 ? `${keyVal(ys[0])}年かつ${keyVal(ys[1])}年` : `${keyVal(ys[0])}年かつ制作年なし`;
      html = `<p><b>${esc(a)}</b>に当てはまる曲はありません。制作年は1曲に1つだけです。</p>` +
        `<div class="note-acts"><button type="button" data-fix="last">${esc(ys.length > 1 ? `${keyVal(ys[ys.length - 1])}年だけにする` : "制作年なしをやめる")}</button>` +
        `<button type="button" data-fix="any">どれか1つでよい（${num(count(st.keys, "any"))}曲）</button></div>`;
    } else if (st.yearUnset && idx.pending) {
      html = `<p class="soft">年を読み込み中の ${num(idx.pending)} 曲は「制作年なし」に含めていません。</p>`;
    } else if (st.proposal && ys.length > 1) {
      html = `<p class="soft"><span class="prop">提案中の仕様</span> 複数の制作年は「どれかの年」として扱います。タグのつなぎ方はそのままです。</p>`;
    }
    box.innerHTML = html;
    box.hidden = !html;
    box.classList.toggle("is-warn", html.includes("ありません"));
  }

  // ---------- sheet: every condition, logic, removal counts ----------
  function renderSheet() {
    const box = $("sheet");
    if (!st.sheet || !condCount()) { box.hidden = true; box.innerHTML = ""; document.body.classList.remove("sheet-open"); return; }
    document.body.classList.add("sheet-open");
    const total = count();
    const rows = [...years(), ...(st.yearUnset ? ["unset"] : []), ...st.keys.filter((k) => keyKind(k) === "tag")].map((k) => {
      const without = k === "unset" ? count(st.keys, st.mode, false) : count(st.keys.filter((x) => x !== k));
      const kind = k === "unset" || keyKind(k) === "year" ? "制作年" : "タグ";
      const lab = k === "unset" ? "なし" : keyKind(k) === "year" ? `${keyVal(k)}年` : keyVal(k);
      return `<li class="c-row${st.sheetFocus === k ? " is-focus" : ""}" data-k="${esc(k)}"><span class="c-kind">${kind}</span><span class="c-val">${esc(lab)}</span>` +
        `<span class="c-n">外すと ${num(without)}曲</span><button type="button" class="icon-btn" data-remove="${esc(k)}" aria-label="${esc(k === "unset" ? "制作年なし" : spoken(k))} を外す（${without}曲になる）"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12 19 17.6 17.6 19 12 13.4 6.4 19 5 17.6 10.6 12 5 6.4z"/></svg></button></li>`;
    });
    const logic = condCount() > 1 ? `<fieldset class="logic"><legend>つなぎ方</legend>` +
      `<label><input type="radio" name="mode" value="all" ${st.mode === "all" ? "checked" : ""}> すべて満たす <span>${num(count(st.keys, "all"))}曲</span></label>` +
      `<label><input type="radio" name="mode" value="any" ${st.mode === "any" ? "checked" : ""}> どれか1つ <span>${num(count(st.keys, "any"))}曲</span></label></fieldset>` : "";
    box.innerHTML = `<div class="sheet-head"><h2 id="sheetTitle">条件 ${condCount()}件</h2><span class="sheet-n">${num(total)}曲</span></div>` +
      `<ul class="c-list" aria-label="条件">${rows.join("")}</ul>${logic}` +
      `<div class="sheet-foot"><button type="button" class="btn-quiet" id="sheetClear">すべて外す</button><span class="grow"></span><button type="button" class="btn" id="sheetClose">${num(total)}曲を見る</button></div>`;
    box.hidden = false;
  }
  function openSheet(focusKey) {
    st.sheet = true; st.sheetFocus = focusKey || null;
    renderSheet();
    const target = focusKey ? $("sheet").querySelector(`.c-row[data-k="${CSS.escape(focusKey)}"] button`) : $("sheet").querySelector("button,input");
    target?.focus();
  }
  function closeSheet() {
    st.sheet = false; renderSheet();
    ([$("tMore"), $("tLogic")].find((b) => b && !b.hidden) || $("q")).focus();
  }

  // ---------- results ----------
  function renderResults() {
    const list = results();
    const n = list.length;
    const desc = !condCount() && !st.text.trim() ? "すべての曲" :
      [condCount() ? (condCount() === 1 ? "1つの条件に一致" : st.mode === "all" ? `${condCount()}つの条件すべてに一致` : `${condCount()}つの条件のどれかに一致`) : "",
        st.text.trim() ? `曲名・アーティストに「${st.text.trim()}」` : ""].filter(Boolean).join("・");
    $("resultsBar").innerHTML = `<b class="count" aria-hidden="true">${num(n)}</b><span class="count-unit">曲</span> <span class="desc">${esc(desc)}</span><span class="grow"></span>` +
      `<span class="sort">新しく追加した順</span><button type="button" class="btn-quiet" id="selToggle" aria-pressed="${st.selecting}">${st.selecting ? "選ぶのをやめる" : "まとめて選ぶ"}</button>`;
    const shown = list.slice(0, st.limit);
    $("rows").innerHTML = shown.map((r) => rowHtml(r)).join("");
    $("rows").classList.toggle("is-selecting", st.selecting);
    $("more").innerHTML = n > st.limit ? `<button type="button" class="btn-quiet" id="moreBtn">さらに表示（残り ${num(n - st.limit)}曲）</button>` : "";
    renderEmpty(n);
    renderSelbar(list);
  }
  function rowHtml(r) {
    const s = idx.states[r.id];
    const yr = s?.effective.find((t) => t.kind === "year")?.value;
    const sib = idx.sameName.get(`${r.title}|${r.version}|${r.artist}`) || [];
    const fmtCount = new Set(sib.map((x) => x.content_hash)).size;
    const copies = r.content_hash ? (idx.byHash.get(r.content_hash) || []).length : 1;
    const badges = [];
    if (fmtCount > 1) badges.push(`<span class="badge">${FMT[r.fmt]}・同名${fmtCount}件</span>`);
    else if (copies > 1) badges.push(`<span class="badge badge-soft">同じ内容 ${copies}件</span>`);
    if (st.pinned.has(r.id)) badges.push(`<span class="pin">保存後、条件から外れました</span>`);
    const open = st.open === r.id;
    const sel = st.selected.has(r.id);
    return `<li class="row${open ? " is-open" : ""}" data-id="${r.id}">` +
      (st.selecting ? `<label class="row-check"><input type="checkbox" data-sel="${r.id}" ${sel ? "checked" : ""} aria-label="${esc(r.title)} を選ぶ"></label>` : "") +
      `<button type="button" class="row-main" data-id="${r.id}" ${open ? 'aria-current="true"' : ""} aria-label="${esc(r.title + (r.version ? ` (${r.version})` : ""))}、${esc(r.artist || "アーティスト情報なし")}${fmtCount > 1 ? `、${FMT[r.fmt]}` : ""}">` +
      `<span class="r-title${r.artist ? "" : " is-bare"}">${esc(r.title)}${r.version ? ` <span class="r-ver">(${esc(r.version)})</span>` : ""}</span>` +
      `<span class="r-sub"><span class="r-meta-n">${yr ?? "—"}・${dur(r.dur)}</span>${esc(r.artist || "アーティスト情報なし")} ${badges.join(" ")}</span></button>` +
      `<span class="r-year">${yr ?? "—"}</span><span class="r-dur">${dur(r.dur)}</span>` +
      `<button type="button" class="r-add" tabindex="-1" aria-hidden="true">＋</button></li>`;
  }
  function renderEmpty(n) {
    const box = $("empty");
    if (n || (!condCount() && !st.text.trim())) { box.hidden = true; box.innerHTML = ""; return; }
    const opts = [];
    for (const k of [...st.keys, ...(st.yearUnset ? ["unset"] : [])]) {
      const c = k === "unset" ? count(st.keys, st.mode, false) : count(st.keys.filter((x) => x !== k));
      if (c) opts.push({ c, html: `<button type="button" data-remove="${esc(k)}">${esc(k === "unset" ? "制作年なし" : label(k))} を外す <b>${num(c)}曲</b></button>` });
    }
    if (st.mode === "all" && condCount() > 1) { const c = count(st.keys, "any"); if (c) opts.push({ c, html: `<button type="button" data-fix="any">どれか1つでよい <b>${num(c)}曲</b></button>` }); }
    if (st.text.trim()) { const c = count(st.keys, st.mode, st.yearUnset, ""); if (c) opts.push({ c, html: `<button type="button" data-fix="text">文字「${esc(st.text.trim())}」をやめる <b>${num(c)}曲</b></button>` }); }
    opts.sort((a, b) => a.c - b.c);
    box.innerHTML = `<p class="empty-h">当てはまる曲はありません</p>${opts.length ? `<p class="empty-sub">条件を1つゆるめると：</p><div class="relax">${opts.slice(0, 5).map((o) => o.html).join("")}</div>` : ""}`;
    box.hidden = false;
  }
  function renderSelbar(list) {
    const bar = $("selbar");
    if (!st.selecting) { bar.hidden = true; return; }
    const visible = new Set(list.map((r) => r.id));
    const sel = [...st.selected];
    const shown = sel.filter((id) => visible.has(id));
    const hiddenN = sel.length - shown.length;
    const noId = shown.filter((id) => !D.tracks[id].content_hash).length;
    const editable = shown.length - noId;
    bar.innerHTML = `<span><b>${sel.length}</b>曲を選択中</span>` +
      (hiddenN ? `<span class="soft">表示中でない ${hiddenN}曲はタグ編集に含めません</span>` : "") +
      (noId ? `<span class="soft">ファイル確認中の ${noId}曲は編集できません</span>` : "") +
      `<span class="grow"></span><button type="button" class="btn" id="batchEdit" ${editable ? "" : "disabled"}>${editable ? `${editable}曲のタグを編集` : "タグを編集"}</button>`;
    bar.hidden = false;
  }

  // ---------- side: dock (unchanged context) or track sheet ----------
  function renderSide() {
    const side = $("side");
    document.body.classList.toggle("detail-open", st.open !== null || !!st.edit);
    if (st.edit) { side.innerHTML = editorHtml(); bindEditorDom(); return; }
    if (st.open === null) { side.innerHTML = dockHtml(); return; }
    side.innerHTML = detailHtml(D.tracks[st.open]);
  }
  function dockHtml() {
    return `<div class="dock"><p class="dock-k">追加先 <span>曲の ＋ でここに入ります</span></p><p class="dock-name">再生待ち</p><p class="dock-sub">手で選んだ曲 4 ・自動選曲 3</p>` +
      `<p class="dock-note">（追加先ドックは #198 の対象外。#170 のまま）</p></div>`;
  }
  const backLabel = () => `${num(results().length)}曲の一覧に戻る`;
  function detailHtml(r) {
    const s = idx.states[r.id];
    const yearTag = s?.effective.find((t) => t.kind === "year");
    const tags = s ? s.effective.filter((t) => t.kind === "tag") : [];
    const sib = (idx.sameName.get(`${r.title}|${r.version}|${r.artist}`) || []).filter((x) => x.content_hash !== r.content_hash);
    const copies = r.content_hash ? (idx.byHash.get(r.content_hash) || []).filter((x) => x.id !== r.id) : [];
    const ro = S.isReadOnly();
    let yearText;
    if (!s) yearText = "—";
    else if (yearTag) yearText = `${yearTag.value}年`;
    else if (s.metadata_status === "pending") yearText = "年を読み込み中";
    else if (s.manual.year.mode === "unset") yearText = "制作年なし";
    else yearText = "制作年なし";
    const notes = [];
    if (s && !yearTag && s.manual.year.mode === "auto" && ["conflict", "invalid", "future"].includes(s.year_status)) {
      const vals = s.candidates.map((c) => `${c.raw_value}（${SEM[c.semantic]}）`).join("・");
      const why = { conflict: "ファイルの中で年が食い違っています", invalid: "ファイルの年が読めません", future: "ファイルの年が未来になっています" }[s.year_status];
      notes.push(`<div class="d-note"><p><b>${why}</b>：${esc(vals)}</p>${!ro ? `<button type="button" class="link" data-act="edit-year">年を選ぶ</button>` : ""}</div>`);
    }
    if (sib.length) notes.push(`<div class="d-note is-soft"><p>同じ名前の別のファイル：${sib.map((x) => `<button type="button" class="link" data-goto="${x.id}">${FMT[x.fmt]}（${esc(x.path.split("/").slice(-2, -1)[0])}）</button>`).join("、")}。タグは別々です。</p></div>`);
    if (copies.length) notes.push(`<div class="d-note is-soft"><p>同じ内容のファイルがほかに ${copies.length}件あります。タグは共有されます。</p></div>`);
    if (!r.content_hash) notes.push(`<div class="d-note is-soft"><p>ファイルを確認中のため、タグを編集できません。</p></div>`);
    const maxShown = 16;
    const showAll = st.tagsAll || tags.length <= maxShown + 2;
    const filt = st.tagFilter.trim();
    const visTags = (showAll ? tags : tags.slice(0, maxShown)).filter((t) => !filt || norm(t.value).includes(norm(filt)));
    const tagBlock = tags.length ? `<div class="d-tags">` +
      (st.tagsAll && tags.length > maxShown ? `<label class="mini-field"><span class="vh">タグを絞り込む</span><input id="dTagFilter" type="search" placeholder="${tags.length}件から探す" value="${esc(st.tagFilter)}"></label>` : "") +
      `<ul class="chips" aria-label="タグ ${tags.length}件">${visTags.map((t) => `<li><button type="button" class="chip" data-find="${esc(t.key)}" aria-label="タグ ${esc(t.value)} で探す">${esc(t.value)}</button></li>`).join("")}</ul>` +
      (!showAll ? `<button type="button" class="link" data-act="tags-all">すべて ${tags.length}件を見る</button>` : "") + `</div>` : `<p class="soft">タグはありません</p>`;
    return `<div class="detail" role="region" aria-labelledby="dTitle">` +
      `<div class="d-top"><button type="button" class="back" data-act="close"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15.4 5 8.4 12l7 7-1.4 1.4L5.6 12l8.4-8.4z"/></svg><span>${esc(backLabel())}</span></button></div>` +
      `<div class="d-body"><h2 id="dTitle" tabindex="-1" class="d-title${r.artist ? "" : " is-bare"}">${esc(r.title)}${r.version ? ` <span class="r-ver">(${esc(r.version)})</span>` : ""}</h2>` +
      `<p class="d-artist">${esc(r.artist || "アーティスト情報なし")}</p>` +
      `<p class="d-facts"><span>${dur(r.dur)}</span><span>${FMT[r.fmt]}</span><span class="${yearTag ? "" : "soft"}">${esc(yearText)}</span></p>` +
      `${notes.join("")}<h3 class="d-h">タグ <span>${tags.length}</span></h3>${tagBlock}` +
      `<div class="d-acts"><button type="button" class="btn" data-act="edit" ${ro || !r.content_hash ? "disabled" : ""}>タグと年を編集</button>` +
      (ro ? `<p class="soft">タグの保存先が読み取り専用です（新しい版のプレイヤーで作られた可能性があります）。表示はできます。</p>` : "") + `</div>` +
      `<details class="tech" ${st.tech ? "open" : ""} id="dTech"><summary>ファイルとタグの出所</summary>${techHtml(r, s)}</details></div></div>`;
  }
  function techHtml(r, s) {
    const copies = r.content_hash ? (idx.byHash.get(r.content_hash) || []) : [r];
    const tagRows = s ? s.effective.filter((t) => t.kind === "tag") : [];
    const by = (o) => tagRows.filter((t) => t.origin === o).map((t) => esc(t.value));
    const origin = s ? [
      ["ファイルから", by("embedded")], ["手動で追加", by("manual")], ["ファイルと手動の両方", by("both")],
      ["外したファイルのタグ", s.manual.suppressed_auto_tags.map(esc)],
    ].filter(([, v]) => v.length).map(([k, v]) => `<dt>${k}</dt><dd>${v.join("、")}</dd>`).join("") : "";
    const yearMode = !s ? "" : s.manual.year.mode === "set" ? `手動で ${s.manual.year.value}年に指定` : s.manual.year.mode === "unset" ? "手動で「年なし」に指定" : "ファイルから自動";
    const status = !s ? "" : { resolved: "決定", missing: "年の情報なし", conflict: "同じ優先度の年が食い違う", invalid: "日付として読めない", future: "未来の年" }[s.year_status];
    return `<dl class="kv">` +
      copies.map((c, i) => `<dt>${i ? "同じ内容のファイル" : "ファイル"}</dt><dd class="path">${esc(c.path)}</dd>`).join("") +
      `<dt>形式</dt><dd>${FMT[r.fmt]}・${dur(r.dur)}</dd>` +
      `<dt>内容の識別</dt><dd class="mono">${r.content_hash ? esc(r.content_hash) : "未確認"}</dd>` +
      (s ? `<dt>制作年の決め方</dt><dd>${yearMode}（ファイルの年：${s.auto_year ?? status}）</dd>` +
        `<dt>ファイル内の年</dt><dd>${s.candidates.length ? s.candidates.map((c) => `${esc(c.raw_value)} <span class="soft">${SEM[c.semantic]}・${esc(c.raw_key)}</span>`).join("<br>") : "なし"}</dd>` : "") +
      origin + `</dl><p class="soft">音源ファイルは書き換えません。タグの追加・外す操作はこのプレイヤーの記録だけを変えます。</p>`;
  }

  // ---------- editor: the same sheet, made editable ----------
  function openEditor(ids, opts = {}) {
    const rows = ids.map((id) => D.tracks[id]).filter((r) => r.content_hash);
    if (!rows.length) return;
    st.edit = {
      targets: rows.map((r) => ({ id: r.id, path: r.path, hash: r.content_hash })),
      revision: S.revision(), from: opts.from ?? (ids.length === 1 ? ids[0] : null),
      year: null, add: [], remove: [], yearOpen: !!opts.yearOpen, filter: "", showAll: false, menu: null,
      error: null, info: null, busy: false, targetsOpen: false, snap: null,
    };
    st.edit.snap = hashesOf(st.edit).map((h) => S.stateOf(h)); // what the editor shows until an explicit reload
    renderSide();
    focusSide(opts.yearOpen ? "input[name=year]" : "#eAdd");
  }
  function hashesOf(e) { return [...new Set(e.targets.map((t) => t.hash))]; }
  function targetStates(e) { return e.snap || hashesOf(e).map((h) => S.stateOf(h)); }
  function presence(e) {
    // counted per displayed track, as the user selected them; copies share one record
    const hs = hashesOf(e), snap = targetStates(e);
    const byHash = new Map(hs.map((h, i) => [h, snap[i]]));
    const ss = e.targets.map((t) => byHash.get(t.hash));
    const m = new Map();
    for (const s of ss) for (const t of s.effective) if (t.kind === "tag") {
      const p = m.get(t.value) || { value: t.value, n: 0, emb: false };
      p.n++; if (t.origin !== "manual") p.emb = true;
      m.set(t.value, p);
    }
    return { list: [...m.values()], total: ss.length, states: ss };
  }
  function editorHtml() {
    const e = st.edit, P = presence(e), N = P.total, batch = e.targets.length > 1, dataN = hashesOf(e).length;
    const first = D.tracks[e.targets[0].id];
    const head = batch ? `${e.targets.length}曲のタグと年` : "タグと年を編集";
    const sub = batch ? `<button type="button" class="link" data-act="targets" aria-expanded="${e.targetsOpen}">対象の${e.targets.length}曲${dataN < e.targets.length ? `（保存されるデータ ${dataN}件）` : ""}</button>` : `<span>${esc(first.title)}${first.version ? ` (${esc(first.version)})` : ""}</span>`;
    const targets = batch && e.targetsOpen ? `<ul class="targets">${e.targets.map((t) => `<li>${esc(D.tracks[t.id].title)} <span class="soft">${FMT[D.tracks[t.id].fmt]}</span></li>`).join("")}</ul><p class="soft">開いた時点で表示されていた曲です。絞り込みを変えても増減しません。${dataN < e.targets.length ? "同じ内容のコピーは1件として保存されます。" : ""}</p>` : "";
    // ---- year
    const ys = P.states.map((s) => s.effective.find((t) => t.kind === "year")?.value ?? null);
    const dist = new Map(); ys.forEach((y) => dist.set(y, (dist.get(y) || 0) + 1));
    const s0 = P.states[0];
    const curYear = batch ? [...dist].map(([y, c]) => `${y ? `${y}年` : "なし"} ${c}曲`).join("・") : (ys[0] ? `${ys[0]}年` : "なし");
    const curMode = batch ? "" : s0.manual.year.mode === "set" ? "（指定）" : s0.manual.year.mode === "unset" ? "（指定）" : s0.auto_year !== null ? "（ファイルから）" : "";
    const y = e.year;
    const autoVals = [...new Set(P.states.map((s) => s.auto_year))];
    const autoText = autoVals.length === 1 ? (autoVals[0] ? `${autoVals[0]}年` : "なし") : "曲ごとに異なる";
    const yearMode = y ? y.mode : batch ? "keep" : s0.manual.year.mode;
    const yearVal = y?.mode === "set" ? y.value : !batch && s0.manual.year.mode === "set" ? s0.manual.year.value : "";
    const cands = batch ? [] : s0.candidates;
    const yearOpts = `<fieldset class="year-opts"><legend class="vh">制作年の決め方</legend>` +
      (batch ? `<label><input type="radio" name="year" value="keep" ${yearMode === "keep" ? "checked" : ""}> 変更しない</label>` : "") +
      `<label><input type="radio" name="year" value="auto" ${yearMode === "auto" ? "checked" : ""}> ファイルに従う <span class="soft">${autoText}</span></label>` +
      `<label class="set"><input type="radio" name="year" value="set" ${yearMode === "set" ? "checked" : ""}> 年を指定 <input type="text" inputmode="numeric" maxlength="4" id="eYear" aria-label="制作年（4桁）" value="${esc(yearVal)}" placeholder="2015"></label>` +
      `<label><input type="radio" name="year" value="unset" ${yearMode === "unset" ? "checked" : ""}> 年なしにする</label></fieldset>` +
      (cands.length ? `<p class="cands"><span class="soft">ファイル内の年：</span>${cands.map((c) => `<button type="button" class="chip chip-s" data-cand="${esc(c.raw_value)}" ${/^\d{4}$/.test(c.raw_value) ? "" : "disabled"}>${esc(c.raw_value)} <span>${SEM[c.semantic]}</span></button>`).join("")}${s0.year_status !== "resolved" && s0.year_status !== "missing" ? `<span class="warn-s">${{ conflict: "食い違い", invalid: "読めない値", future: "未来の年" }[s0.year_status]}</span>` : ""}</p>` : "");
    const yearErr = y?.mode === "set" && !/^\d{4}$/.test(String(y.value)) ? `<p class="field-err" id="eYearErr">4桁の年を入れてください</p>` : "";
    // ---- tags
    const pres = new Map(P.list.map((p) => [p.value, p]));
    const items = [...P.list.map((p) => p.value), ...e.add.filter((v) => !pres.has(v))];
    const filt = e.filter.trim();
    const filtered = items.filter((v) => !filt || norm(v).includes(norm(filt)));
    const cap = narrow() ? 12 : 24;
    const many = !filt && !e.showAll && filtered.length > cap + 4;
    const visible = many ? filtered.slice(0, cap) : filtered;
    // keep pending changes in view even when folded
    for (const v of [...e.add, ...e.remove]) if (many && !visible.includes(v) && filtered.includes(v)) visible.push(v);
    const exact = items.some((v) => norm(v) === norm(filt));
    const known = filt ? idx.tags.filter((t) => norm(t.value).includes(norm(filt)) && !items.includes(t.value)).sort((a, b) => b.count - a.count).slice(0, 4) : [];
    const addRow = filt && !exact ? `<li class="t-new"><button type="button" class="tag-add" data-add="${esc(filt)}">＋「${esc(filt)}」を${batch ? `${e.targets.length}曲すべてに` : ""}付ける</button></li>` + known.map((k) => `<li class="t-new"><button type="button" class="tag-add is-known" data-add="${esc(k.value)}">＋「${esc(k.value)}」 <span class="soft">${num(k.count)}曲で使用</span></button></li>`).join("") : "";
    const tagLis = visible.map((v) => {
      const p = pres.get(v);
      const isAdd = e.add.includes(v), isRem = e.remove.includes(v);
      const partial = p && p.n < N;
      // one tag = one button: press to remove, press again to take it back
      const allWord = batch ? `${e.targets.length}曲すべて` : "";
      let b;
      if (isRem) b = `<button type="button" class="t-item is-rem" data-unrem="${esc(v)}" aria-label="「${esc(v)}」を外すのをやめる"><span class="t-v">${esc(v)}</span><span class="t-g" aria-hidden="true">戻す</span></button>`;
      else if (isAdd && (!p || partial)) b = `<button type="button" class="t-item is-add" data-unadd="${esc(v)}" aria-label="「${esc(v)}」を付けるのをやめる"><span class="t-v">＋${esc(v)}</span><span class="t-g" aria-hidden="true">×</span></button>`;
      else if (partial) b = `<button type="button" class="t-item is-part" data-menu="${esc(v)}" aria-haspopup="true" aria-expanded="${e.menu === v}" aria-label="「${esc(v)}」は${N}件中${p.n}件。変更する"><span class="t-v">${esc(v)}</span><span class="t-g" aria-hidden="true">${p.n}/${N}</span></button>`;
      else b = `<button type="button" class="t-item" data-rem="${esc(v)}" aria-label="「${esc(v)}」を${allWord ? allWord + "から" : ""}外す"><span class="t-v">${esc(v)}</span><span class="t-g" aria-hidden="true">×</span></button>`;
      const menu = e.menu === v ? `<span class="t-menu" role="group" aria-label="「${esc(v)}」"><button type="button" data-add="${esc(v)}">${allWord}に付ける</button><button type="button" data-rem="${esc(v)}">${allWord}から外す</button></span>` : "";
      return `<li class="t-li">${b}${menu}</li>`;
    }).join("");
    const supp = [...new Set(P.states.flatMap((s) => s.manual.suppressed_auto_tags))].filter((v) => !e.add.includes(v));
    const suppBlock = supp.length ? `<details class="supp"><summary>外したファイルのタグ ${supp.length}件</summary><ul>${supp.map((v) => `<li><span>${esc(v)}</span><button type="button" class="t-act" data-add="${esc(v)}">戻す</button></li>`).join("")}</ul></details>` : "";
    // ---- diff
    const diff = [];
    if (y && y.mode !== "keep") diff.push(`<li class="df-year">制作年 ${batch ? "" : `${ys[0] ?? "なし"} → `}${y.mode === "set" ? `${esc(y.value)}年` : y.mode === "unset" ? "なし" : `ファイルに従う（${autoText}）`}</li>`);
    for (const v of e.add) diff.push(`<li class="df-add">＋${esc(v)}</li>`);
    for (const v of e.remove) diff.push(`<li class="df-rem">−${esc(v)}</li>`);
    const embRemoved = e.remove.filter((v) => pres.get(v)?.emb);
    const canSave = diff.length && !e.busy && !yearErr && !["identity_changed", "store_read_only"].includes(e.error?.code) && e.error?.code !== "stale_revision";
    const err = e.error ? errorHtml(e.error) : "";
    const info = e.info ? `<div class="banner is-info" role="status">${e.info}</div>` : "";
    return `<div class="detail is-edit" role="region" aria-labelledby="eTitle">` +
      `<div class="d-top"><button type="button" class="back" data-act="cancel"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15.4 5 8.4 12l7 7-1.4 1.4L5.6 12l8.4-8.4z"/></svg><span>やめる</span></button></div>` +
      `<div class="d-body"><h2 id="eTitle" tabindex="-1" class="e-title">${head}</h2><p class="e-sub">${sub}</p>${targets}` +
      `<section class="e-sec" aria-labelledby="eTagH"><h3 class="d-h" id="eTagH">タグ <span>${items.length}</span></h3>` +
      `<label class="mini-field add"><span class="vh">タグを付ける・探す</span><input id="eAdd" type="text" enterkeyhint="done" autocomplete="off" placeholder="${items.length > 12 ? `付ける、または ${items.length}件から探す` : "タグを付ける"}" value="${esc(e.filter)}"></label>` +
      `<ul class="t-list" aria-label="タグ">${addRow}${tagLis}</ul>` +
      (many ? `<button type="button" class="link" data-act="showall">ほか ${filtered.length - visible.length}件も表示</button>` : "") +
      suppBlock + `</section>` +
      `<details class="e-sec e-year" id="eYearBox" ${e.yearOpen || (y && y.mode !== "keep") ? "open" : ""}><summary><span>制作年</span><span class="e-cur">${esc(curYear)}${curMode}</span>${!batch && ["conflict", "invalid", "future"].includes(s0.year_status) && s0.manual.year.mode === "auto" ? `<span class="warn-s">${{ conflict: "食い違い", invalid: "読めない値", future: "未来の年" }[s0.year_status]}</span>` : ""}${y && y.mode !== "keep" ? `<span class="chg">変更あり</span>` : ""}</summary>${yearOpts}${yearErr}</details></div>` +
      `<div class="e-foot">${info}${err}` +
      `<div class="diff" aria-live="polite">${diff.length ? `<p class="df-h">保存する変更 ${diff.length}件${batch ? `（${e.targets.length}曲）` : ""}</p><ul>${diff.join("")}</ul>` : `<p class="df-h soft">変更はまだありません</p>`}` +
      (embRemoved.length ? `<p class="df-note">「${embRemoved.map(esc).join("」「")}」はファイルにある値です。ファイルは変えず、このプレイヤーで外します。</p>` : "") + `</div>` +
      `<div class="e-btns"><button type="button" class="btn-quiet" data-act="cancel">やめる</button><button type="button" class="btn" data-act="save" ${canSave ? "" : "disabled"} aria-keyshortcuts="Control+Enter">${e.busy ? "保存中…" : "保存"}</button></div></div></div>`;
  }
  function errorHtml(er) {
    const e = st.edit;
    const name = esc(D.tracks[e.targets[0].id].title);
    switch (er.code) {
      case "persist_failed": return `<div class="banner is-err" role="alert"><p><b>保存できませんでした</b>（書き込みに失敗）。下書きはそのままです。</p><button type="button" data-act="save">もう一度保存</button></div>`;
      case "busy": return `<div class="banner is-err" role="alert"><p>別の保存が終わっていません。下書きはそのままです。</p><button type="button" data-act="save">もう一度保存</button></div>`;
      case "stale_revision": return `<div class="banner is-err" role="alert"><p><b>ほかの操作でタグが更新されました。</b>下書きは残しています。最新を読み込んでから保存してください。</p><button type="button" data-act="reload">最新を読み込む</button></div>`;
      case "identity_changed": return `<div class="banner is-err" role="alert"><p><b>${e.targets.length > 1 ? "対象のうち1曲" : `「${name}」`}のファイルが入れ替わっています。</b>別の内容になったファイルには、この下書きを適用しません。</p><button type="button" data-act="discard">下書きを閉じる</button></div>`;
      case "store_read_only": return `<div class="banner is-err" role="alert"><p><b>タグの保存先が読み取り専用になりました。</b>保存できません。下書きは閉じるまで残ります。</p></div>`;
      default: return `<div class="banner is-err" role="alert"><p>${esc(er.message)}</p></div>`;
    }
  }
  function bindEditorDom() {
    const add = $("eAdd");
    if (add) add.addEventListener("input", () => { st.edit.filter = add.value; rerenderEditor("#eAdd"); });
    const yr = $("eYear");
    if (yr) yr.addEventListener("input", () => { st.edit.year = { mode: "set", value: yr.value.trim() }; rerenderEditor("#eYear"); });
  }
  function rerenderEditor(focusSel) {
    const side = $("side");
    const a = document.activeElement;
    const keep = focusSel || (a && side.contains(a) ? selectorFor(a) : null);
    const caret = a && "selectionStart" in a ? a.selectionStart : null;
    const scroller = side.querySelector(".d-body"), top = scroller?.scrollTop;
    side.innerHTML = editorHtml(); bindEditorDom();
    if (scroller && side.querySelector(".d-body")) side.querySelector(".d-body").scrollTop = top;
    if (keep) { const el = side.querySelector(keep); if (el) { el.focus(); if (caret != null && "setSelectionRange" in el) try { el.setSelectionRange(caret, caret); } catch {} } }
  }
  function selectorFor(el) {
    if (el.id) return `#${el.id}`;
    for (const at of ["data-act", "data-add", "data-rem", "data-unadd", "data-unrem", "data-menu", "data-cand"]) if (el.hasAttribute(at)) return `[${at}="${CSS.escape(el.getAttribute(at))}"]`;
    if (el.name === "year") return `input[name=year][value=${el.value}]`;
    return null;
  }
  function draftTag(op, v) {
    const e = st.edit;
    v = v.normalize("NFC").trim();
    if (!v) return;
    const P = presence(e);
    const p = P.list.find((x) => x.value === v);
    e.menu = null;
    if (op === "add") { e.remove = e.remove.filter((x) => x !== v); if (!p || p.n < P.total) { if (!e.add.includes(v)) e.add.push(v); } }
    if (op === "rem") { e.add = e.add.filter((x) => x !== v); if (p && !e.remove.includes(v)) e.remove.push(v); }
    if (op === "unadd") e.add = e.add.filter((x) => x !== v);
    if (op === "unrem") e.remove = e.remove.filter((x) => x !== v);
  }
  function buildRequest() {
    const e = st.edit;
    const patch = {};
    if (e.year && e.year.mode !== "keep") patch.year_change = e.year.mode === "set" ? { mode: "set", value: Number(e.year.value) } : { mode: e.year.mode };
    if (e.add.length) patch.add = [...e.add];
    if (e.remove.length) patch.remove = [...e.remove];
    return { targets: e.targets.map((t) => ({ path: t.path, expected_hash: t.hash })), expected_revision: e.revision, patch };
  }
  function save() {
    const e = st.edit;
    const req = buildRequest();
    window.FKP.lastRequest = JSON.parse(JSON.stringify(req));
    e.busy = true; e.error = null; e.info = null; rerenderEditor();
    setTimeout(() => {
      try {
        const res = S.update(req);
        const from = e.from;
        const ids = e.targets.map((t) => t.id);
        st.edit = null;
        rebuild();
        for (const id of ids) if (!matchConds(id, st.keys, st.mode, st.yearUnset) && (condCount())) st.pinned.add(id);
        if (from !== null) st.open = from;
        render();
        focusSide("#dTitle") || focusRow(ids[0]);
        if (res.changed) toast(`保存しました${res.changed > 1 || ids.length > 1 ? `（${ids.length}曲・データ${res.changed}件）` : ""}`);
        else toast("変更はありませんでした（すでにその状態です）");
      } catch (er) {
        e.busy = false; e.error = { code: er.code, message: er.message };
        if (er.code === "store_read_only") rebuild();
        rerenderEditor("[data-act=save], [data-act=reload], [data-act=discard]");
        const b = $("side").querySelector(".banner button"); if (b) b.focus();
      }
    }, 120);
  }
  function reloadDraft() {
    const e = st.edit;
    const before = presence(e).list.map((p) => p.value);
    const changedId = e.targets.find((t) => D.tracks[t.id].content_hash !== t.hash);
    if (changedId) { e.error = { code: "identity_changed" }; rerenderEditor(); return; }
    e.revision = S.revision();
    e.snap = hashesOf(e).map((h) => S.stateOf(h));
    rebuild();
    const after = presence(e).list.map((p) => p.value);
    const gained = after.filter((v) => !before.includes(v)), lost = before.filter((v) => !after.includes(v));
    // a draft change that the other edit already made is now a no-op; drop it from the draft
    e.add = e.add.filter((v) => { const p = presence(e).list.find((x) => x.value === v); return !p || p.n < presence(e).total; });
    e.error = null;
    e.info = `最新を読み込みました。${gained.length || lost.length ? `ほかの操作で${gained.map((v) => `「${esc(v)}」が付き`).join("、")}${lost.map((v) => `「${esc(v)}」が外れ`).join("、")}ていました。` : ""}下書きはそのまま重ねています。`;
    renderResults();
    rerenderEditor("[data-act=save]");
  }
  function cancelEdit() {
    const e = st.edit;
    const had = e.add.length || e.remove.length || (e.year && e.year.mode !== "keep");
    const from = e.from;
    st.edit = null;
    if (from !== null) st.open = from;
    render();
    if (had) toast("下書きを破棄しました", "戻す", () => { st.edit = e; st.open = from; render(); focusSide("#eTitle"); });
    if (from !== null) focusSide("#dTitle"); else focusRow(e.targets[0].id, true);
  }

  // ---------- open / close detail ----------
  function openDetail(id) {
    if (st.edit) { const e = st.edit, had = e.add.length || e.remove.length || (e.year && e.year.mode !== "keep"); st.edit = null; if (had) toast("下書きを破棄しました", "戻す", () => { st.edit = e; st.open = e.from; render(); focusSide("#eTitle"); }); }
    st.open = id; st.tech = false; st.tagsAll = false; st.tagFilter = "";
    renderSide(); markOpenRow();
    focusSide("#dTitle");
  }
  function closeDetail() {
    const id = st.open;
    st.open = null; st.edit = null;
    renderSide(); markOpenRow();
    focusRow(id);
  }
  function markOpenRow() {
    for (const li of $("rows").children) {
      const on = Number(li.dataset.id) === st.open;
      li.classList.toggle("is-open", on);
      const b = li.querySelector(".row-main");
      if (on) b.setAttribute("aria-current", "true"); else b.removeAttribute("aria-current");
    }
  }
  function focusSide(sel) { const el = $("side").querySelector(sel); if (el) { el.focus({ preventScroll: false }); return true; } return false; }
  function focusRow(id, sel) {
    const b = sel && st.selecting ? $("batchEdit") : $("rows").querySelector(`.row-main[data-id="${id}"]`);
    if (b) { b.focus(); b.scrollIntoView({ block: "nearest" }); }
  }

  // ---------- toast / live ----------
  let toastTimer;
  function toast(msg, act, fn) {
    const t = $("toast");
    t.innerHTML = `<span>${esc(msg)}</span>${act ? `<button type="button" id="toastAct">${esc(act)}</button>` : ""}`;
    t.hidden = false;
    if (act) $("toastAct").onclick = () => { t.hidden = true; fn(); };
    clearTimeout(toastTimer);
    if (!new URLSearchParams(location.search).has("capture")) toastTimer = setTimeout(() => (t.hidden = true), 6000);
  }
  function announce(m) { $("live").textContent = m; }

  // ---------- render ----------
  function render() {
    renderSentence(); renderSheet(); renderResults(); renderSide(); renderSuggest();
  }

  // ---------- events ----------
  const q = $("q");
  q.addEventListener("input", () => {
    st.text = q.value; st.pinned.clear(); st.limit = 60;
    st.suggest.items = buildSuggest(q.value); st.suggest.open = true; st.suggest.active = 0; st.suggest.expanded = false;
    renderSuggest(); renderResults();
  });
  q.addEventListener("focus", () => { if (q.value.trim()) { st.suggest.items = buildSuggest(q.value); st.suggest.open = true; renderSuggest(); } });
  q.addEventListener("keydown", (ev) => {
    const sg = st.suggest;
    if (ev.key === "ArrowDown" && sg.open) { sg.active = Math.min(sg.items.length - 1, sg.active + 1); renderSuggest(); ev.preventDefault(); }
    else if (ev.key === "ArrowUp" && sg.open) { sg.active = Math.max(0, sg.active - 1); renderSuggest(); ev.preventDefault(); }
    else if (ev.key === "Enter" && sg.open && sg.items.length) { chooseSuggest(sg.active); ev.preventDefault(); }
    else if (ev.key === "Escape") { if (sg.open) closeSuggest(); else if (q.value) { q.value = ""; st.text = ""; renderResults(); } ev.preventDefault(); ev.stopPropagation(); }
    else if (ev.key === "Backspace" && !q.value && st.keys.length) { removeKey(st.keys[st.keys.length - 1]); }
  });
  $("suggest").addEventListener("mousedown", (ev) => ev.preventDefault());
  $("suggest").addEventListener("click", (ev) => { const o = ev.target.closest("[data-i]"); if (o) chooseSuggest(Number(o.dataset.i)); });
  q.addEventListener("blur", () => setTimeout(() => { if (document.activeElement !== q) { st.suggest.open = false; renderSuggest(); } }, 0));

  document.addEventListener("click", (ev) => {
    const t = ev.target.closest("button, input[type=checkbox], input[type=radio]");
    if (!t) return;
    if (t.closest("#demo")) return;
    const d = t.dataset;
    if (t.id === "tClear" || t.id === "sheetClear") return clearAll();
    if (t.id === "tLogic" || t.id === "tMore") return st.sheet ? closeSheet() : openSheet();
    if (t.id === "sheetClose") return closeSheet();
    if (t.id === "selToggle") { st.selecting = !st.selecting; if (!st.selecting) st.selected.clear(); renderResults(); $("selToggle").focus(); return; }
    if (t.id === "moreBtn") { st.limit += 120; renderResults(); return; }
    if (t.id === "batchEdit") { const vis = new Set(results().map((r) => r.id)); return openEditor([...st.selected].filter((id) => vis.has(id))); }
    if (d.sel !== undefined) { const id = Number(d.sel); t.checked ? st.selected.add(id) : st.selected.delete(id); renderSelbar(results()); return; }
    if (d.open !== undefined) return openSheet(d.open);
    if (d.remove !== undefined) {
      const k = d.remove;
      const inSheet = !!t.closest("#sheet");
      if (k === "unset") setConds(() => (st.yearUnset = false)); else removeKey(k);
      if (inSheet) { if (condCount()) $("sheet").querySelector(".c-row button")?.focus(); else q.focus(); } else q.focus();
      return;
    }
    if (d.fix === "any") { setConds(() => (st.mode = "any")); return; }
    if (d.fix === "last") { const ys = years(); setConds(() => { if (ys.length > 1) st.keys = st.keys.filter((k) => keyKind(k) !== "year" || k === ys[ys.length - 1]); else st.yearUnset = false; }); return; }
    if (d.fix === "text") { q.value = ""; st.text = ""; setConds(() => {}); return; }
    if (t.name === "mode") { setConds(() => (st.mode = t.value)); t.closest("#sheet")?.querySelector(`input[value=${t.value}]`)?.focus(); return; }
    if (t.classList.contains("row-main")) return openDetail(Number(d.id));
    if (d.find !== undefined) { addKey(d.find); if (narrow()) closeDetail(); return; }
    if (d.goto !== undefined) { openDetail(Number(d.goto)); markOpenRow(); return; }
    // detail
    if (d.act === "close") return closeDetail();
    if (d.act === "tags-all") { st.tagsAll = true; renderSide(); focusSide("#dTagFilter"); return; }
    if (d.act === "edit") return openEditor([st.open]);
    if (d.act === "edit-year") return openEditor([st.open], { yearOpen: true });
    // editor
    if (!st.edit) return;
    const e = st.edit;
    if (d.act === "cancel") return cancelEdit();
    if (d.act === "save") return save();
    if (d.act === "reload") return reloadDraft();
    if (d.act === "discard") { const from = e.from; st.edit = null; st.open = null; rebuild(); render(); focusRow(from ?? e.targets[0].id); toast("下書きを閉じました。入れ替わったファイルは開き直して確認できます"); return; }
    if (d.act === "showall") { e.showAll = true; return rerenderEditor("#eAdd"); }
    if (d.act === "targets") { e.targetsOpen = !e.targetsOpen; return rerenderEditor("[data-act=targets]"); }
    if (d.add !== undefined) { draftTag("add", d.add); if (t.classList.contains("tag-add")) e.filter = ""; return rerenderEditor(t.classList.contains("tag-add") ? "#eAdd" : `[data-unadd="${CSS.escape(d.add)}"], [data-rem="${CSS.escape(d.add)}"], [data-menu="${CSS.escape(d.add)}"]`); }
    if (d.rem !== undefined) { draftTag("rem", d.rem); return rerenderEditor(`[data-unrem="${CSS.escape(d.rem)}"]`); }
    if (d.unadd !== undefined) { draftTag("unadd", d.unadd); return rerenderEditor("#eAdd"); }
    if (d.unrem !== undefined) { draftTag("unrem", d.unrem); return rerenderEditor(`[data-rem="${CSS.escape(d.unrem)}"], [data-menu="${CSS.escape(d.unrem)}"]`); }
    if (d.menu !== undefined) { e.menu = e.menu === d.menu ? null : d.menu; return rerenderEditor(e.menu ? `.t-menu button` : `[data-menu="${CSS.escape(d.menu)}"]`); }
    if (d.cand !== undefined) { e.year = { mode: "set", value: d.cand }; return rerenderEditor(`[data-cand="${CSS.escape(d.cand)}"]`); }
    if (t.name === "year") { e.year = t.value === "set" ? { mode: "set", value: $("eYear").value.trim() || "" } : { mode: t.value }; if (t.value === "set") return rerenderEditor("#eYear"); return rerenderEditor(); }
  });
  document.addEventListener("input", (ev) => {
    if (ev.target.id === "dTagFilter") { st.tagFilter = ev.target.value; renderSide(); const f = $("dTagFilter"); f.focus(); f.setSelectionRange(f.value.length, f.value.length); }
  });
  document.addEventListener("toggle", (ev) => {
    if (ev.target.id === "dTech") st.tech = ev.target.open;
    if (ev.target.id === "eYearBox" && st.edit) st.edit.yearOpen = ev.target.open;
  }, true);
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "/" && document.activeElement === document.body) { q.focus(); ev.preventDefault(); return; }
    if (ev.target.id === "eAdd" && ev.key === "Enter") {
      ev.preventDefault();
      const v = ev.target.value.trim();
      if (v) { draftTag("add", v); st.edit.filter = ""; rerenderEditor("#eAdd"); }
      return;
    }
    if (st.edit && ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) { const b = $("side").querySelector("[data-act=save]:not(:disabled)"); if (b) save(); ev.preventDefault(); return; }
    if (ev.key === "Escape") {
      if (st.edit?.menu) { const m = st.edit.menu; st.edit.menu = null; rerenderEditor(`[data-menu="${CSS.escape(m)}"]`); return; }
      if (st.edit && !st.edit.busy) { cancelEdit(); return; }
      if (st.sheet) { closeSheet(); return; }
      if (st.open !== null) { closeDetail(); return; }
    }
  });
  window.addEventListener("resize", () => renderSentence());

  // ---------- demo states (not product UI) ----------
  const K = { y2015: "year:2015", y2014: "year:2014", jp: "tag:日本人トラックメーカー", anison: "tag:アニソンremix", t2015: "tag:2015", pop: "tag:Pop" };
  const heavy = ["year:2015", K.jp, K.anison, "tag:Funkot", "tag:Pop", "tag:ピークタイム", "tag:コール", "tag:女性ボーカル", "tag:真夜中のテレビ放送が終わったあとにだけ流れる幻のファンコット特集"];
  function type(text) { q.value = text; q.dispatchEvent(new Event("input")); q.focus(); }
  function three() { st.keys = [K.y2015, K.jp, K.anison]; }
  const SC = {
    base: () => {},
    "type-2015": () => type("2015"),
    "type-jp": () => { st.keys = [K.y2015]; render(); type("日本人"); },
    "type-anison": () => { st.keys = [K.y2015, K.jp]; render(); type("アニソン"); },
    "type-pop": () => type("pop"),
    three,
    "three-sheet": () => { three(); render(); openSheet(); },
    eight: () => { st.keys = heavy.slice(0, 7); st.yearUnset = false; st.mode = "any"; },
    "eight-sheet": () => { st.keys = heavy.slice(0, 7); st.mode = "any"; render(); openSheet(); },
    nine: () => { st.keys = [...heavy]; st.mode = "any"; },
    "nine-sheet": () => { st.keys = [...heavy]; st.mode = "any"; render(); openSheet(); },
    zero: () => { st.keys = [K.y2015, K.jp, K.anison, "tag:盆踊り", "tag:演歌remix"]; },
    "two-years": () => { st.keys = [K.y2014, K.y2015, K.jp]; },
    "two-years-proposal": () => { st.proposal = true; $("demoProposal").checked = true; st.keys = [K.y2014, K.y2015, K.jp]; },
    unset: () => { st.yearUnset = true; st.keys = [K.jp]; },
    detail: () => { three(); render(); openDetail(F.signalMp3.id); },
    "detail-tech": () => { three(); render(); openDetail(F.signalMp3.id); st.tech = true; renderSide(); },
    "detail-conflict": () => { st.keys = [K.jp]; render(); openDetail(F.conflict.id); },
    "detail-many": () => { three(); render(); openDetail(F.many.id); },
    "detail-many-all": () => { three(); render(); openDetail(F.many.id); st.tagsAll = true; renderSide(); },
    "detail-copy": () => { three(); render(); openDetail(F.copyA.id); },
    "detail-bare": () => { openDetail(F.bare.id); },
    "detail-long": () => { three(); render(); openDetail(F.longTitle.id); },
    edit: () => { three(); render(); openDetail(F.signalMp3.id); openEditor([F.signalMp3.id]); draftTag("add", "コール"); draftTag("rem", "Pop"); rerenderEditor(); },
    "edit-year": () => { st.keys = [K.jp]; render(); openDetail(F.conflict.id); openEditor([F.conflict.id], { yearOpen: true }); st.edit.year = { mode: "set", value: "2015" }; rerenderEditor(); },
    "edit-many": () => { three(); render(); openDetail(F.huge.id); openEditor([F.huge.id]); },
    "edit-many-find": () => { three(); render(); openDetail(F.huge.id); openEditor([F.huge.id]); st.edit.filter = "neo"; rerenderEditor("#eAdd"); },
    batch: () => { three(); st.selecting = true; [F.signalMp3, F.signalFlac, F.copyA, F.copyB, F.conflict].forEach((r) => st.selected.add(r.id)); render(); $("batchEdit").click(); },
    "batch-menu": () => { SC.batch(); draftTag("add", "コール"); draftTag("rem", "Pop"); st.edit.menu = "ピークタイム"; rerenderEditor(); },
    fail: () => { SC.edit(); S.setNext("persist_failed"); save(); },
    stale: () => { SC.edit(); S.setNext("stale_revision"); save(); },
    "stale-reloaded": () => { SC.edit(); S.setNext("stale_revision"); save(); setTimeout(() => reloadDraft(), 200); },
    identity: () => { SC.edit(); S.setNext("identity_changed"); save(); },
    readonly: () => { S.setReadOnly(true); rebuild(); three(); render(); openDetail(F.signalMp3.id); },
    saved: () => { SC.edit(); save(); },
    "saved-out": () => { three(); render(); openDetail(F.signalMp3.id); openEditor([F.signalMp3.id]); draftTag("rem", "アニソンremix"); save(); },
  };
  const sel = $("demoScn");
  sel.innerHTML = Object.keys(SC).map((k) => `<option>${k}</option>`).join("");
  sel.addEventListener("change", () => { location.search = `?s=${sel.value}`; });
  $("demoToggle").addEventListener("click", (ev) => { const d = $("demo"); d.classList.toggle("is-open"); ev.currentTarget.setAttribute("aria-expanded", d.classList.contains("is-open")); });
  $("demoNext").addEventListener("change", (ev) => S.setNext(ev.target.value));
  $("demoProposal").addEventListener("change", (ev) => { st.proposal = ev.target.checked; render(); });

  window.FKP = { st, render, rebuild, count, results, idx: () => idx, S, D, lastRequest: null, save, reloadDraft, openEditor, openDetail };
  document.fonts?.ready.then(() => renderSentence());
  rebuild();
  const params = new URLSearchParams(location.search);
  if (params.get("theme")) document.documentElement.dataset.theme = params.get("theme");
  if (params.has("capture")) document.body.classList.add("capture");
  const scn = params.get("s") || "base";
  sel.value = scn;
  render();
  (SC[scn] || SC.base)();
  if (!["type-2015", "type-jp", "type-anison", "type-pop"].includes(scn)) render();
  if (st.edit) rerenderEditor();

})();

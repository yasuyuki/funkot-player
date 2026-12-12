/* In-page stand-in for list_track_tags / update_track_tags.
   Adapted from the #198 Claude prototype (cf582d6). Changes for #199:
   - a tag's identity is its ASCII-folded value (Tag::key in src-tauri/src/track_tags.rs),
     so "Pop" and "POP" are one tag and one condition, as the product already does;
   - 128 scalars per tag and 128 effective tags per track are refused as invalid_input;
   - every documented error code can be produced by the demo bar.
   Embedded metadata (path, hash, genres, candidates) is frozen; saves touch only `manual`. */
(function () {
  const D = window.FKDATA;
  for (const h in D.media) Object.freeze(D.media[h].genres), Object.freeze(D.media[h].candidates), Object.freeze(D.media[h]);
  let revision = 1;
  let readOnly = false;
  const NOW_YEAR = 2026;
  const MAX_TAGS = 128, MAX_SCALARS = 128;
  const SEM_RANK = { recording: 0, generic: 1, release: 2 };
  const fold = (v) => v.replace(/[A-Z]/g, (c) => c.toLowerCase());
  const clean = (v) => String(v).trim().normalize("NFC");

  function autoYear(m) {
    if (m.metadata_status === "pending") return { year: null, status: "missing" };
    if (m.year_status && m.year_status !== "resolved") return { year: null, status: m.year_status };
    const c = m.candidates.filter((x) => x.semantic in SEM_RANK).sort((a, b) => a.rank - b.rank);
    if (!c.length) return { year: null, status: "missing" };
    const y = Number(c[0].raw_value);
    if (!Number.isInteger(y) || y < 1000) return { year: null, status: "invalid" };
    if (y > NOW_YEAR) return { year: null, status: "future" };
    return { year: y, status: "resolved" };
  }

  function effectiveTags(m, man) {
    const sup = new Set(man.suppressed_auto_tags.map(fold));
    const out = new Map();
    for (const g of m.genres) if (!sup.has(fold(g)) && !out.has(fold(g))) out.set(fold(g), { value: g, origin: "embedded" });
    for (const a of man.manual_additions) {
      const k = fold(a), e = out.get(k);
      if (e) { e.origin = "both"; e.value = a; } else out.set(k, { value: a, origin: "manual" });
    }
    return out;
  }

  function stateOf(hash) {
    const m = D.media[hash], man = D.manual[hash];
    const auto = autoYear(m);
    const eff = [];
    let year = null, yearOrigin = null;
    if (man.year.mode === "set") { year = man.year.value; yearOrigin = auto.year === year ? "both" : "manual"; }
    else if (man.year.mode === "auto" && auto.year !== null) { year = auto.year; yearOrigin = "embedded"; }
    if (year !== null) eff.push({ key: `year:${year}`, kind: "year", value: String(year), origin: yearOrigin });
    for (const [k, t] of effectiveTags(m, man)) eff.push({ key: `tag:${k}`, kind: "tag", value: t.value, origin: t.origin });
    return {
      content_hash: hash, effective: eff,
      manual: { year: { ...man.year }, manual_additions: [...man.manual_additions], suppressed_auto_tags: [...man.suppressed_auto_tags] },
      auto_year: auto.year, year_status: auto.status, metadata_status: m.metadata_status,
      candidates: m.candidates,
      embedded: m.genres,
      diagnostics: auto.status === "conflict" ? ["same-rank year candidates disagree"] : auto.status === "invalid" ? ["year candidate is not a date"] : auto.status === "future" ? ["year candidate is in the future"] : [],
    };
  }

  function stateForRow(r) { return r.content_hash ? stateOf(r.content_hash) : null; }

  let nextOutcome = "ok";
  const err = (code, message) => Object.assign(new Error(message), { code });

  function update(req) {
    const outcome = nextOutcome; nextOutcome = "ok";
    if (outcome === "busy") throw err("busy", "another tag save is running");
    if (outcome === "stale_revision") simulateOtherWriter(req.targets[0]);
    if (outcome === "identity_changed") simulateReplacedFile(req.targets[0]);
    if (outcome === "store_read_only") { readOnly = true; revision++; }
    if (readOnly) throw err("store_read_only", "the manual tag store is read only");
    if (req.expected_revision !== `r${revision}`) throw err("stale_revision", "tags changed after the editor opened");
    for (const t of req.targets) {
      const row = D.tracks.find((r) => r.path === t.path);
      if (!row || !row.content_hash) throw err("identity_unavailable", "target has no identity");
      if (row.content_hash !== t.expected_hash) throw err("identity_changed", "target content changed");
    }
    const p = req.patch;
    const add = (p.add || []).map(clean), remove = (p.remove || []).map(clean);
    if ([...add, ...remove].some((v) => !v || [...v].length > MAX_SCALARS || /[\u0000-\u001f]/.test(v))) throw err("invalid_input", "tag value is empty, too long or has a control character");
    if (add.some((v) => remove.map(fold).includes(fold(v)))) throw err("invalid_input", "a value is both added and removed");
    const ys = p.year_change;
    if (ys && ys.mode === "set" && !(Number.isInteger(ys.value) && ys.value >= 1000 && ys.value <= NOW_YEAR)) throw err("invalid_input", "year out of range");
    const hashes = [...new Set(req.targets.map((t) => t.expected_hash))];
    const next = {};
    for (const h of hashes) {
      const man = JSON.parse(JSON.stringify(D.manual[h])), m = D.media[h];
      if (ys) man.year = ys.mode === "set" ? { mode: "set", value: ys.value } : { mode: ys.mode };
      for (const v of add) {
        man.suppressed_auto_tags = man.suppressed_auto_tags.filter((x) => fold(x) !== fold(v));
        const i = man.manual_additions.findIndex((x) => fold(x) === fold(v));
        if (i >= 0) man.manual_additions[i] = v;
        else if (!m.genres.some((g) => fold(g) === fold(v))) man.manual_additions.push(v);
      }
      for (const v of remove) {
        man.manual_additions = man.manual_additions.filter((x) => fold(x) !== fold(v));
        if (m.genres.some((g) => fold(g) === fold(v)) && !man.suppressed_auto_tags.some((x) => fold(x) === fold(v))) man.suppressed_auto_tags.push(v);
      }
      if (effectiveTags(m, man).size > MAX_TAGS) throw err("invalid_input", "more than 128 tags");
      next[h] = man;
    }
    if (outcome === "persist_failed") throw err("persist_failed", "could not write track-tags.json");
    let changed = 0, no_op = 0;
    for (const h of hashes) {
      if (JSON.stringify(next[h]) === JSON.stringify(D.manual[h])) no_op++;
      else { D.manual[h] = next[h]; changed++; }
    }
    if (changed) revision++;
    return { snapshot: null, changed, no_op };
  }

  function simulateOtherWriter(t) {
    const row = D.tracks.find((r) => r.path === t.path);
    const man = D.manual[row.content_hash];
    if (!man.manual_additions.includes("要確認")) man.manual_additions.push("要確認");
    revision++;
  }
  function simulateReplacedFile(t) {
    const row = D.tracks.find((r) => r.path === t.path);
    const h = `${row.content_hash}-new`;
    D.media[h] = Object.freeze({ genres: Object.freeze(["Funkot"]), candidates: Object.freeze([]), metadata_status: "ready" });
    D.manual[h] = { year: { mode: "auto" }, manual_additions: [], suppressed_auto_tags: [] };
    row.content_hash = h; // the revision is left alone so the hash check, not the revision, catches it
  }

  window.FKSERVICE = {
    stateOf, stateForRow, update, fold, clean, MAX_TAGS, MAX_SCALARS, NOW_YEAR,
    revision: () => `r${revision}`,
    setNext: (o) => { nextOutcome = o; },
    peekNext: () => nextOutcome,
    isReadOnly: () => readOnly,
    setReadOnly: (v) => { readOnly = v; revision++; },
  };
})();

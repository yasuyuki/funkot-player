/* In-page stand-in for list_track_tags / update_track_tags (src/lib/tauri.ts at 1475efc).
   Only two kinds exist: year and tag. An embedded genre and a typed value are one tag.
   The "audio file" data (path, hash, embedded metadata) is frozen; edits touch only `manual`. */
(function () {
  const D = window.FKDATA;
  for (const h in D.media) Object.freeze(D.media[h].genres), Object.freeze(D.media[h].candidates), Object.freeze(D.media[h]);
  let revision = 1;
  let readOnly = false;
  const NOW_YEAR = 2026;
  const SEM_RANK = { recording: 0, generic: 1, release: 2 };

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

  function stateOf(hash) {
    const m = D.media[hash], man = D.manual[hash];
    const auto = autoYear(m);
    const eff = [];
    let year = null, yearOrigin = null;
    if (man.year.mode === "set") { year = man.year.value; yearOrigin = auto.year === year ? "both" : "manual"; }
    else if (man.year.mode === "auto" && auto.year !== null) { year = auto.year; yearOrigin = "embedded"; }
    if (year !== null) eff.push({ key: `year:${year}`, kind: "year", value: String(year), origin: yearOrigin });
    const emb = new Set(m.genres.filter((g) => !man.suppressed_auto_tags.includes(g)));
    const add = new Set(man.manual_additions);
    const seen = new Set();
    for (const v of [...m.genres, ...man.manual_additions]) {
      if (seen.has(v) || (!emb.has(v) && !add.has(v))) continue;
      seen.add(v);
      eff.push({ key: `tag:${v}`, kind: "tag", value: v, origin: emb.has(v) && add.has(v) ? "both" : emb.has(v) ? "embedded" : "manual" });
    }
    return {
      content_hash: hash, effective: eff,
      manual: { year: { ...man.year }, manual_additions: [...man.manual_additions], suppressed_auto_tags: [...man.suppressed_auto_tags] },
      auto_year: auto.year, year_status: auto.status, metadata_status: m.metadata_status,
      candidates: m.candidates, diagnostics: auto.status === "conflict" ? ["same-rank year candidates disagree"] : auto.status === "invalid" ? ["year candidate is not a date"] : [],
    };
  }

  function list() {
    const tracks = {};
    for (const r of D.tracks) if (r.content_hash) tracks[r.path] = stateOf(r.content_hash);
    return { revision: `r${revision}`, ready: true, store_status: readOnly ? "read_only" : "ok", tracks };
  }
  function stateForRow(r) { return r.content_hash ? stateOf(r.content_hash) : null; }

  let nextOutcome = "ok";
  const err = (code, message) => Object.assign(new Error(message), { code });

  function update(req) {
    const outcome = nextOutcome; nextOutcome = "ok";
    if (outcome === "busy") throw err("busy", "another tag save is running");
    if (outcome === "stale_revision") simulateOtherWriter(req.targets[0]);
    if (outcome === "identity_changed") simulateReplacedFile(req.targets[0]);
    if (outcome === "store_read_only") readOnly = true;
    if (readOnly) throw err("store_read_only", "the manual tag store is read only");
    if (req.expected_revision !== `r${revision}`) throw err("stale_revision", "tags changed after the editor opened");
    for (const t of req.targets) {
      const row = D.tracks.find((r) => r.path === t.path);
      if (!row || !row.content_hash) throw err("identity_unavailable", "target has no identity");
      if (row.content_hash !== t.expected_hash) throw err("identity_changed", "target content changed");
    }
    const p = req.patch;
    if ((p.add || []).some((v) => p.remove?.includes(v))) throw err("invalid_input", "a value is both added and removed");
    if (outcome === "persist_failed") throw err("persist_failed", "could not write track-tags.json");
    const hashes = [...new Set(req.targets.map((t) => t.expected_hash))];
    let changed = 0, no_op = 0;
    for (const h of hashes) {
      const man = D.manual[h], m = D.media[h];
      const before = JSON.stringify(man);
      if (p.year_change) man.year = p.year_change.mode === "set" ? { mode: "set", value: p.year_change.value } : { mode: p.year_change.mode };
      for (const v of p.add || []) {
        man.suppressed_auto_tags = man.suppressed_auto_tags.filter((x) => x !== v);
        if (!m.genres.includes(v) && !man.manual_additions.includes(v)) man.manual_additions.push(v);
      }
      for (const v of p.remove || []) {
        man.manual_additions = man.manual_additions.filter((x) => x !== v);
        if (m.genres.includes(v) && !man.suppressed_auto_tags.includes(v)) man.suppressed_auto_tags.push(v);
      }
      if (JSON.stringify(man) === before) no_op++; else changed++;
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
    list, stateOf, stateForRow, update,
    revision: () => `r${revision}`,
    setNext: (o) => { nextOutcome = o; },
    isReadOnly: () => readOnly,
    setReadOnly: (v) => { readOnly = v; revision++; },
  };
})();

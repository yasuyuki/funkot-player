/* Synthetic library. Taken unchanged in substance from the #198 Claude prototype (cf582d6,
   design/tag-two-kinds-claude/data.js) so the integrated candidate (#199) runs on known fixtures.
   Synthetic library for the #198 prototype. No real track, artist or file.
   Shapes follow the current contract (src/lib/tauri.ts at 1475efc):
   a tag key is `year:<value>` or `tag:<value>`, and an effective tag carries
   origin embedded | manual | both. Built deterministically so screenshots and
   checks repeat. */
(function () {
  let seed = 198;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
  const pick = (a) => a[Math.floor(rnd() * a.length)];

  // ---------- tag vocabulary (≈2,600 names) ----------
  const core = [
    "Funkot", "Pop", "Dance", "House", "Breakbeat", "Hardcore", "Trance", "Eurobeat", "Hip Hop", "Jungle",
    "日本人トラックメーカー", "アニソンremix", "ボカロ", "ゲーム音楽", "盆踊り", "演歌remix", "シティポップ", "VTuber",
    "夏", "夜", "朝", "雨", "ドライブ", "練習用", "ピークタイム", "クールダウン", "コール", "シンガロング", "女性ボーカル",
    "男性ボーカル", "インスト", "ライブ音源", "DJ Mix素材", "お気に入り", "要確認", "ジャカルタ", "メダン", "スラバヤ",
  ];
  const a = ["Neo", "Hyper", "Deep", "Night", "Sunset", "Retro", "Future", "Lo-fi", "Tropical", "Dark", "Happy", "Mega", "Cyber", "Acid", "Soul"];
  const b = ["Funkot", "House", "Breaks", "Disco", "Bass", "Pop", "Rave", "Groove", "Dangdut", "Koplo", "Remix", "Edit", "Bootleg", "Mashup"];
  const places = ["渋谷", "梅田", "名古屋", "札幌", "福岡", "那覇", "仙台", "金沢", "高松", "横浜", "神戸", "京都"];
  const things = ["系", "向け", "セット", "枠", "ナイト", "祭", "部"];
  const vocab = new Set(core);
  for (const x of a) for (const y of b) vocab.add(`${x} ${y}`);
  for (const p of places) for (const t of things) vocab.add(`${p}${t}`);
  for (let i = 1; vocab.size < 2600; i++) vocab.add(`イベント#${String(i).padStart(3, "0")}`);
  const vocabList = [...vocab];
  // weights: core names are common, long tail is rare
  const weighted = (() => {
    const out = [];
    vocabList.forEach((v, i) => { const w = i < core.length ? 40 : i < 260 ? 4 : 1; for (let k = 0; k < w; k++) out.push(v); });
    return out;
  })();

  const titlesA = ["銀河", "放課後", "月面", "鋼鉄", "星屑", "真夜中", "最終電車", "屋上", "夕立", "蛍光", "高架下", "深海", "電脳", "灯台", "観覧車", "砂丘", "路地裏", "合図"];
  const titlesB = ["シグナル", "パレード", "ダンスホール", "ラジオ", "スピードライン", "ハートビート", "ロケット", "ステップ", "サイレン", "ループ", "フラッシュ", "トレイン", "メモリー", "コール"];
  const versions = ["", "", "Funkot Remix", "Extended", "180 Mix", "Bootleg", "Radio Edit", "Funkot Edit", "Club Mix"];
  const artists = ["鉄塔ガールズ", "夜行性ペンギン", "金魚鉢レコーズ", "ねこまたドライブ", "Kid Runo", "SeKa", "Komi Nota", "Hasesu", "MC Nayaga", "Moka Moji", "電子レンジ部", "Sorahana", "DJ Tamaki", "Lunar Kites", "Pakde Remix"];
  const fmts = ["mp3", "mp3", "mp3", "flac", "flac", "m4a", "ogg", "wav"];

  const tracks = [];   // rows shown in the library
  const media = {};    // by content hash: embedded metadata (read only)
  const manual = {};   // by content hash: the manual store (schema 2 shape)
  let n = 0;
  const hashOf = () => `h${(++n).toString(16).padStart(6, "0")}${Math.floor(rnd() * 1e6).toString(16)}`;

  const usedNames = new Set();
  function addTrack(t, emb, man) {
    const hash = t.hash || hashOf();
    const fmt = t.fmt || pick(fmts);
    let title = t.title;
    if (!title) {
      // bulk names stay unique so only the hand-placed MP3/FLAC pair reads as "same name"
      for (let i = 0; !title || usedNames.has(`${title}|${t.version}|${t.artist}`); i++) {
        title = `${pick(titlesA)}${pick(titlesB)}${i > 3 ? ` ${["II", "III", "Zero", "Next", "Neo"][i % 5]}${i > 8 ? i : ""}` : ""}`;
        if (!t.artist) t.artist = pick(artists);
      }
    }
    usedNames.add(`${title}|${t.version}|${t.artist}`);
    const row = {
      id: tracks.length,
      path: t.path || `D:/Music/Funkot/${(t.artist || "unknown").replace(/\s/g, "_")}/${title}${t.version ? ` (${t.version})` : ""}.${fmt}`,
      title, version: t.version ?? "", artist: t.artist ?? pick(artists),
      dur: t.dur || 170 + Math.floor(rnd() * 200), fmt, content_hash: hash,
      added: t.added ?? tracks.length,
    };
    tracks.push(row);
    if (!media[hash]) {
      media[hash] = Object.assign({ genres: [], candidates: [], metadata_status: "ready" }, emb || {});
      manual[hash] = Object.assign({ year: { mode: "auto" }, manual_additions: [], suppressed_auto_tags: [] }, man || {});
    }
    return row;
  }
  const yearCand = (y, semantic = "recording", key = "TDRC") => ({ raw_key: key, raw_value: String(y), semantic, rank: { recording: 0, generic: 1, release: 2, original: 3 }[semantic] });
  const someTags = (k) => { const s = new Set(); while (s.size < k) s.add(pick(weighted)); return [...s]; };

  // ---------- hand-placed tracks for the scenarios (newest first) ----------
  const F = {};
  F.signalMp3 = addTrack({ title: "放課後シグナル", version: "Funkot Remix", artist: "ねこまたドライブ", fmt: "mp3", dur: 298, path: "D:/Music/Funkot/ねこまたドライブ/放課後シグナル (Funkot Remix).mp3" },
    { genres: ["Pop", "Funkot", "日本人トラックメーカー"], candidates: [yearCand(2015)] },
    { manual_additions: ["アニソンremix", "Pop"] });
  F.signalFlac = addTrack({ title: "放課後シグナル", version: "Funkot Remix", artist: "ねこまたドライブ", fmt: "flac", dur: 301, path: "D:/Music/Lossless/ねこまたドライブ/放課後シグナル (Funkot Remix).flac" },
    { genres: ["Funkot", "日本人トラックメーカー", "アニソンremix"], candidates: [yearCand(2015, "generic", "DATE")] });
  F.copyA = addTrack({ title: "月面行進曲", version: "180 Mix", artist: "夜行性ペンギン", fmt: "mp3", dur: 274, path: "D:/Music/Funkot/夜行性ペンギン/月面行進曲 (180 Mix).mp3", hash: "hcopy0001" },
    { genres: ["Funkot", "日本人トラックメーカー"], candidates: [yearCand(2015)] }, { manual_additions: ["アニソンremix", "ピークタイム"] });
  F.copyB = addTrack({ title: "月面行進曲", version: "180 Mix", artist: "夜行性ペンギン", fmt: "mp3", dur: 274, path: "E:/Backup/Music/月面行進曲 (180 Mix).mp3", hash: "hcopy0001" });
  F.conflict = addTrack({ title: "鋼鉄商店街ダンスホール", artist: "金魚鉢レコーズ", fmt: "flac", dur: 245 },
    { genres: ["日本人トラックメーカー", "アニソンremix", "Hardcore"], candidates: [yearCand(2014, "recording", "DATE"), yearCand(2015, "recording", "DATE"), yearCand(2016, "release", "RELEASEDATE")], year_status: "conflict" });
  F.bare = addTrack({ title: "track07.wav", artist: "", fmt: "wav", dur: 233, path: "D:/Music/Inbox/track07.wav" }, { genres: [], candidates: [] });
  F.longTitle = addTrack({ title: "星屑ラジオ体操第二 〜真夜中のテレビ放送が終わったあとにだけ流れる幻の三番〜", version: "Funkot Remix", artist: "電子レンジ部 feat. Sorahana", fmt: "m4a", dur: 352 },
    { genres: ["真夜中のテレビ放送が終わったあとにだけ流れる幻のファンコット特集", "日本人トラックメーカー"], candidates: [yearCand(2015, "release", "©day")] }, { manual_additions: ["アニソンremix"] });
  F.many = addTrack({ title: "Funkot Megamix 2015", version: "Continuous", artist: "DJ Tamaki", fmt: "flac", dur: 3720 },
    { genres: ["日本人トラックメーカー", "アニソンremix", "Pop", ...vocabList.slice(40, 70)], candidates: [yearCand(2015, "generic", "YEAR")] },
    { manual_additions: ["DJ Mix素材", "練習用", ...vocabList.slice(300, 312)], suppressed_auto_tags: ["Trance"] });
  media[F.many.content_hash].genres.push("Trance");
  F.huge = addTrack({ title: "全部入りアーカイブ", version: "Archive", artist: "Lunar Kites", fmt: "flac", dur: 5400 },
    { genres: vocabList.slice(80, 160), candidates: [yearCand(2012, "generic", "DATE")] }, { manual_additions: vocabList.slice(400, 434) });
  F.pending = addTrack({ title: "高架下フラッシュ", artist: "Kid Runo", fmt: "mp3" }, { metadata_status: "pending" });
  F.unsetYear = addTrack({ title: "砂丘のロケット", version: "Bootleg", artist: "MC Nayaga", fmt: "mp3" }, { genres: ["Funkot", "Bootleg素材"], candidates: [yearCand(2019)] }, { year: { mode: "unset" } });
  F.future = addTrack({ title: "観覧車メモリー", artist: "SeKa", fmt: "flac" }, { genres: ["Pop"], candidates: [yearCand(2031)], year_status: "future" });
  F.noId = addTrack({ title: "夕立ステップ", version: "Extended", artist: "Komi Nota", fmt: "flac" }, { genres: ["Funkot"], candidates: [yearCand(2015)] });
  F.noId.content_hash = null; // identity not resolved yet: shown, never editable
  F.tag2015 = addTrack({ title: "2015 Summer Call", artist: "Pakde Remix", fmt: "mp3" }, { genres: ["2015", "夏", "Funkot"], candidates: [yearCand(2019)] });

  // 50 more for "2015 + 日本人トラックメーカー + アニソンremix" (53 with the hand-placed ones that qualify)
  for (let i = 0; i < 50; i++) {
    const man = i % 3 === 0 ? { manual_additions: ["アニソンremix"] } : null;
    const g = ["日本人トラックメーカー", ...(man ? [] : ["アニソンremix"]), ...someTags(1 + (i % 3))];
    addTrack({ version: pick(versions), added: 100 + i }, { genres: g, candidates: [yearCand(2015, i % 4 ? "recording" : "generic", i % 4 ? "TDRC" : "DATE")] }, man);
  }
  // similar names and the tag literally called 2015
  for (let i = 0; i < 4; i++) addTrack({}, { genres: ["日本人トラックメイカー", "アニソンremix"], candidates: [yearCand(2015)] });
  for (let i = 0; i < 6; i++) addTrack({}, { genres: ["アニソンRemix", "日本人トラックメーカー"], candidates: [yearCand(2015)] });
  for (let i = 0; i < 12; i++) addTrack({}, { genres: ["POP"], candidates: [yearCand(2010 + i)] });
  for (let i = 0; i < 21; i++) addTrack({}, { genres: ["2015", ...someTags(2)], candidates: [yearCand(2016 + (i % 8))] });
  // Pop from the file, from the user, and both
  for (let i = 0; i < 30; i++) addTrack({}, { genres: someTags(2), candidates: [yearCand(2015)] }, { manual_additions: ["Pop"] });

  // ---------- bulk ----------
  while (tracks.length < 24800) {
    const r = rnd();
    let cands = [];
    let status;
    if (r < 0.04) cands = [];
    else if (r < 0.045) { cands = [yearCand("20l5", "generic", "DATE")]; status = "invalid"; }
    else { const y = 1995 + Math.floor(Math.pow(rnd(), 0.6) * 31); cands = [yearCand(y, rnd() < 0.7 ? "recording" : "generic")]; }
    const k = Math.floor(rnd() * 6);
    const man = rnd() < 0.08 ? { manual_additions: someTags(1) } : null;
    addTrack({ version: pick(versions) }, { genres: someTags(k), candidates: cands, ...(status ? { year_status: status } : {}), metadata_status: rnd() < 0.004 ? "pending" : "ready" }, man);
  }

  window.FKDATA = { tracks, media, manual, featured: F };
})();

// Synthetic library & Schema-2 MockTagService for Issue #198 ("Overprint Two-Plate").
// Authoritative contract: 1475efc31cbceefc31f624c8c0fc7da2bc1ef27a
// - docs/adr/0002-tags-are-year-or-not.md (ONLY 2 kinds: "year" and "tag")
// - docs/track-tags.md, src/lib/tag-filter.ts, src/lib/tag-edit.ts, src-tauri/src/track_tags.rs
// Zero real audio files, zero network, deterministic PRNG.
(function () {
  "use strict";

  const CURRENT_YEAR = 2026;
  const MAX_TAGS = 128;
  const MAX_SCALARS = 128;

  // Deterministic PRNG (Mulberry32 variant)
  let seed = 1982026;
  const rnd = () => {
    seed |= 0;
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const pick = (arr) => arr[Math.floor(rnd() * arr.length)];
  const chance = (p) => rnd() < p;

  // ---- Deep freeze helper for immutable embedded audio metadata ------------
  function deepFreeze(obj) {
    if (obj && typeof obj === "object" && !Object.isFrozen(obj)) {
      Object.freeze(obj);
      for (const k of Object.keys(obj)) deepFreeze(obj[k]);
    }
    return obj;
  }

  // ---- Exact Rust track_tags.rs rules -------------------------------------
  function normalizeTag(raw) {
    const value = String(raw ?? "").trim().normalize("NFC");
    if (!value.length) return { ok: false, error: "empty" };
    for (const ch of value) {
      const code = ch.codePointAt(0);
      if ((code >= 0 && code <= 0x1f) || (code >= 0x7f && code <= 0x9f)) {
        return { ok: false, error: "control" };
      }
    }
    if ([...value].length > MAX_SCALARS) return { ok: false, error: "too_long" };
    return { ok: true, value };
  }

  // Only ASCII uppercase A-Z fold to lowercase, matching Rust Tag::key().
  function asciiFold(value) {
    return String(value).replace(/[A-Z]/g, (c) => c.toLowerCase());
  }

  function tagKey(value) {
    return "tag:" + asciiFold(value);
  }

  function yearKey(year) {
    return "year:" + String(year);
  }

  // ---- Exact Rust audio_metadata.rs year resolution -----------------------
  const SEMANTIC_RANK = { recording: 0, generic: 1, release: 2, original: 3 };

  function validDaysInMonth(year, month) {
    if (month === 2) {
      const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
      return leap ? 29 : 28;
    }
    return [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month] || 0;
  }

  function validIsoTime(raw) {
    let time = raw;
    let offset = null;
    if (time.endsWith("Z")) {
      time = time.slice(0, -1);
    } else {
      const m = /^([^+-]+)([+-].+)$/.exec(time);
      if (m) {
        time = m[1];
        offset = m[2];
      }
    }
    if (offset !== null) {
      if (!/^[+-]\d{2}:\d{2}$/.test(offset)) return false;
      const oh = Number(offset.slice(1, 3));
      const om = Number(offset.slice(4, 6));
      if (oh > 23 || om > 59) return false;
    }
    const [hms, frac] = time.split(".");
    if (frac !== undefined && (!frac.length || !/^\d+$/.test(frac))) return false;
    const parts = hms.split(":");
    if (parts.length < 1 || parts.length > 3) return false;
    const h = Number(parts[0]);
    const m = parts[1] !== undefined ? Number(parts[1]) : 0;
    const s = parts[2] !== undefined ? Number(parts[2]) : 0;
    if (!parts.every((p) => /^\d{2}$/.test(p))) return false;
    return h <= 23 && m <= 59 && s <= 59;
  }

  function parseYear(raw) {
    const trimmed = String(raw ?? "").trim();
    if (!trimmed) return null;
    const tIdx = trimmed.indexOf("T");
    let dateStr = trimmed;
    let hasTime = false;
    if (tIdx >= 0) {
      dateStr = trimmed.slice(0, tIdx);
      const timeStr = trimmed.slice(tIdx + 1);
      if (!validIsoTime(timeStr)) return null;
      hasTime = true;
    }
    const parts = dateStr.split("-");
    if (parts.length > 3 || !/^\d{4}$/.test(parts[0])) return null;
    const y = Number(parts[0]);
    if (y < 1000 || y > 9999) return null;
    if (parts.length === 1 && !hasTime) return y;
    if (parts.length === 2 && !hasTime) {
      if (!/^\d{2}$/.test(parts[1])) return null;
      const m = Number(parts[1]);
      return m >= 1 && m <= 12 ? y : null;
    }
    if (parts.length === 3) {
      if (!/^\d{2}$/.test(parts[1]) || !/^\d{2}$/.test(parts[2])) return null;
      const m = Number(parts[1]);
      const d = Number(parts[2]);
      if (m < 1 || m > 12 || d < 1 || d > validDaysInMonth(y, m)) return null;
      return y;
    }
    return null;
  }

  function resolveYear(candidates, currentYear = CURRENT_YEAR) {
    const autoCands = candidates.filter((c) => SEMANTIC_RANK[c.semantic] <= 2);
    if (!autoCands.length) return { status: "missing", year: null, best: [] };
    const bestRank = Math.min(...autoCands.map((c) => SEMANTIC_RANK[c.semantic]));
    const best = autoCands.filter((c) => SEMANTIC_RANK[c.semantic] === bestRank);
    const parsed = [];
    for (const c of best) {
      for (const piece of String(c.raw_value).split("\n")) {
        const y = parseYear(piece);
        if (y === null) return { status: "invalid", year: null, best };
        parsed.push(y);
      }
    }
    if (parsed.some((y) => y !== parsed[0])) {
      return { status: "conflict", year: null, best };
    }
    if (parsed[0] > currentYear) {
      return { status: "future", year: null, best };
    }
    return { status: "resolved", year: parsed[0], best };
  }

  function effectiveTagsList(autoValues, manual) {
    const suppressedKeys = new Set((manual.suppressed_auto_tags || []).map((v) => asciiFold(v)));
    const map = new Map();
    for (const raw of autoValues) {
      const norm = normalizeTag(raw);
      if (!norm.ok) continue;
      const k = asciiFold(norm.value);
      if (!suppressedKeys.has(k) && !map.has(k)) {
        map.set(k, { key: "tag:" + k, kind: "tag", value: norm.value, origin: "embedded" });
      }
    }
    for (const raw of manual.manual_additions || []) {
      const norm = normalizeTag(raw);
      if (!norm.ok) continue;
      const k = asciiFold(norm.value);
      if (map.has(k)) {
        const ex = map.get(k);
        ex.origin = "both";
        ex.value = norm.value;
      } else {
        map.set(k, { key: "tag:" + k, kind: "tag", value: norm.value, origin: "manual" });
      }
    }
    return [...map.values()].sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  }

  // ---- Synthetic Tag Vocabulary (merged flat pool, zero genre/custom split) ---
  const EMBEDDED_STYLE_NAMES = [
    "Funkot", "アニソンremix", "電波remix", "ボカロremix", "Happy Hardcore", "Breakbeat",
    "Jungle", "Hard House", "Dangdut Koplo", "Jedag Jedug", "Trance", "Eurobeat",
    "Hardstyle", "Drum & Bass", "Future Bass", "Nu Disco", "Speed Garage", "Hi-NRG",
    "J-Core", "Bubblegum Bass", "Footwork", "Ghetto House", "Big Room", "Moombahton",
    "Breakcore", "UK Hardcore", "Kawaii Future Bass", "Gabber", "Electro House", "Tech House",
    "Pop", "Electronic",
    // Distinct spelling variants for search/alias tests
    "anison remix", "アニソンリミックス",
  ];
  const ORIGINS = ["日本人", "インドネシア人", "マレーシア人", "韓国人", "台湾人", "フィリピン人", "タイ人", "ブラジル人"];
  const ROLES = ["トラックメーカー", "ボーカル", "MC", "リミキサー"];
  const MOODS = [
    "多幸感", "疾走感", "泣き", "ネタ曲", "ピアノ", "サイレン", "ベース強め", "ボイスネタ",
    "シンセリード", "サビ早い", "インスト", "コール入り", "ロングイントロ", "ショート", "ドロップ2回", "転調",
    "アコースティック", "お祭り", "深夜向け", "高速180",
  ];
  const EVENT_SEASONS = ["夏", "冬"];
  const WORK_A = ["星屑", "放課後", "電脳", "魔法", "鋼鉄", "南国", "月面", "迷宮", "銀河", "真夜中", "桜色", "疾風", "微熱", "硝子", "虹色", "深海"];
  const WORK_B = ["学園", "少女隊", "交響曲", "探偵団", "行進曲", "ラジオ", "列車", "協奏曲", "物語", "放送局", "商店街", "防衛軍", "喫茶", "図書館", "遊園地", "楽団"];
  const WORK_C = ["", "R", "2", "∞", "Next", "外伝", "Z", "Live"];

  const tagPool = new Set(EMBEDDED_STYLE_NAMES);
  ORIGINS.forEach((o) => ROLES.forEach((r) => tagPool.add(o + r)));
  MOODS.forEach((m) => tagPool.add(m));
  for (let y = 2008; y <= 2026; y++) EVENT_SEASONS.forEach((s) => tagPool.add(`${y}${s}頒布`));
  WORK_A.forEach((a) => WORK_B.forEach((b) => WORK_C.forEach((c) => tagPool.add(`原曲:${a}${b}${c}`))));
  function syl(n) {
    const S = ["ka", "ri", "mo", "su", "na", "to", "ya", "ze", "ru", "ko", "mi", "ta", "ra", "pu", "se", "no", "ha", "ji", "ga", "do"];
    let s = "";
    for (let i = 0; i < n; i++) s += pick(S);
    return s.charAt(0).toUpperCase() + s.slice(1);
  }
  ["DJ", "MC", "Producer", "Crew"].forEach((p) => {
    for (let i = 0; i < 120; i++) tagPool.add(`${p}:${syl(2)}${syl(1)}`);
  });
  tagPool.add("日本人トラックメーカー");
  tagPool.add("日本人トラックメーカー（旧名義）");
  tagPool.add("日本人 trackmaker");
  tagPool.add("原曲がとても長いタイトルのアニメーション作品・第二期オープニング主題歌シリーズ");
  tagPool.add("2015");

  const manualCandidatePool = [...tagPool].filter((t) => !EMBEDDED_STYLE_NAMES.includes(t) && t !== "2015");

  // ---- Artists & Titles ---------------------------------------------------
  const ART_PRE = ["DJ ", "", "", "", "MC ", "", "Kid ", ""];
  const JP_ARTISTS = [
    "夜行性ペンギン", "ねこまたドライブ", "電子レンジ部", "鉄塔ガールズ", "あめふらし工房", "月曜日の象", "ミラーボール商会",
    "そらまめ電機", "灯台守", "三丁目サウンド", "マグカップ団", "ゆうやけ回路", "金魚鉢レコーズ", "白昼夢製作所", "パセリ急行",
  ];
  const artists = [];
  for (let i = 0; i < 720; i++) {
    const r = rnd();
    if (r < 0.25) artists.push(pick(JP_ARTISTS) + (chance(0.5) ? "" : " " + syl(1)));
    else if (r < 0.55) artists.push(pick(ART_PRE) + syl(2 + Math.floor(rnd() * 2)));
    else if (r < 0.8) artists.push(syl(2) + " " + syl(2));
    else artists.push(syl(1) + syl(1) + " feat. " + syl(2));
  }

  const T1 = [
    "夜明けの", "真夏の", "最終電車の", "放課後の", "ネオンの", "雨上がりの", "銀河の", "秘密の", "午前三時の", "屋上の",
    "Midnight ", "Neon ", "Hyper ", "Sunset ", "Kampung ", "Turbo ", "Cosmic ", "Lucky ", "Velvet ", "Rapid ",
  ];
  const T2 = [
    "スピードライン", "ダンスホール", "シグナル", "メロディ", "パレード", "ハイウェイ", "ラブレター", "サイレン", "ステップ", "エンジン",
    "Rush", "Groove", "Signal", "Parade", "Express", "Heartbeat", "Breaker", "Fever", "Rocket", "Shuffle",
  ];
  const MIXES = ["", "", "", " (Funkot Remix)", " (Funkot Edit)", " (180 Mix)", " (Extended)", " (Bootleg)", " (Original Mix)"];
  const FORMATS = ["MP3", "MP3", "MP3", "FLAC", "M4A", "OGG", "WAV"];
  const FOLDERS = ["Music/Funkot", "Music/Funkot/2015", "Music/Downloads", "Music/頒布CD", "Music/Remix", "Music/Old"];

  const songs = [];
  const initialManual = new Map(); // content_hash -> ManualRecord

  const N_BG = 24816;
  for (let i = 0; i < N_BG; i++) {
    const artist = pick(artists);
    let title = pick(T1) + pick(T2) + pick(MIXES);
    if (chance(0.03)) title = pick(T2) + " " + (i % 97);
    if (i >= 100 && i < 126) {
      title = `${i % 2 === 0 ? "Summer 2015" : "2015 Floor"} ${pick(T2)}${pick(MIXES)}`;
    }
    const fmt = pick(FORMATS);
    const folder = pick(FOLDERS);
    const slug = title.replace(/[^\p{L}\p{N}_-]+/gu, "_").slice(0, 28) || "track";
    const path = `${folder}/${slug}_${i}.${fmt.toLowerCase()}`;
    const contentHash = `hash-bg-${String(i).padStart(5, "0")}`;

    const yrRoll = rnd();
    let autoYearVal = null;
    let manualYear = { mode: "auto" };
    const candidates = [];
    if (yrRoll >= 0.07) {
      let y = 2008 + Math.floor(Math.pow(rnd(), 0.8) * 19);
      if (y > 2026) y = 2026;
      if (i >= 100 && i < 165 && y === 2015) y = 2019; // keep text:2015 & tag:2015 distinct from year:2015
      autoYearVal = y;
      candidates.push({
        raw_key: fmt === "FLAC" || fmt === "OGG" ? "DATE" : fmt === "M4A" ? "©day" : "TDRC",
        raw_value: String(y),
        semantic: fmt === "FLAC" || fmt === "OGG" ? "generic" : fmt === "M4A" ? "release" : "recording",
        rank: fmt === "FLAC" || fmt === "OGG" ? 1 : fmt === "M4A" ? 2 : 0,
      });
      if (chance(0.05)) manualYear = { mode: "set", value: y };
    }

    const embeddedGenres = [];
    if (chance(0.82)) embeddedGenres.push("Funkot");
    if (chance(0.13)) embeddedGenres.push("アニソンremix");
    else if (chance(0.03)) embeddedGenres.push(pick(["anison remix", "アニソンリミックス"]));
    if (chance(0.008)) embeddedGenres.push("Pop");
    if (chance(0.24)) embeddedGenres.push(pick(EMBEDDED_STYLE_NAMES.slice(2, 30)));

    const manualAdds = [];
    if (manualAdds.length === 0 && chance(0.28)) manualAdds.push("日本人トラックメーカー");
    else if (chance(0.22)) manualAdds.push("インドネシア人トラックメーカー");
    if (i >= 126 && i < 165) manualAdds.push("2015");
    if (i >= 165 && i < 295) manualAdds.push("Pop");
    const nt = Math.floor(rnd() * 4);
    for (let k = 0; k < nt; k++) {
      const t = pick(manualCandidatePool);
      if (!manualAdds.some((x) => asciiFold(x) === asciiFold(t))) manualAdds.push(t);
    }
    if (autoYearVal && chance(0.25)) manualAdds.push(`${autoYearVal}${pick(EVENT_SEASONS)}頒布`);

    const embedded = deepFreeze({
      genres: [...new Set(embeddedGenres)],
      year_candidates: candidates,
      metadata_status: "ready",
      diagnostics: [],
    });

    songs.push({
      id: i,
      path,
      content_hash: contentHash,
      title,
      artist,
      dur: 150 + Math.floor(rnd() * 260),
      fmt,
      folder,
      plays: chance(0.4) ? Math.floor(Math.pow(rnd(), 3) * 60) : 0,
      added: i,
      analyzed: true,
      funkot: embedded.genres.includes("Funkot"),
      missing: false,
      untitled: false,
      embedded,
    });

    initialManual.set(contentHash, {
      year: manualYear,
      manual_additions: manualAdds,
      suppressed_auto_tags: [],
    });
  }

  // ---- Megamix 114 tags helper --------------------------------------------
  const megamixTags = new Set([
    "Funkot", "アニソンremix", "日本人トラックメーカー", "Pop", "2015夏頒布", "多幸感", "疾走感", "コール入り",
    "ロングイントロ", "ドロップ2回", "転調", "高速180", "お祭り", "サイレン", "シンセリード", "ベース強め",
    "Happy Hardcore", "J-Core", "UK Hardcore", "Eurobeat",
  ]);
  for (const a of WORK_A) {
    for (const b of WORK_B) {
      if (megamixTags.size >= 115) break; // 114 effective + 1 suppressed ("Eurobeat")
      megamixTags.add(`原曲:${a}${b}`);
    }
    if (megamixTags.size >= 115) break;
  }
  const megamixArr = [...megamixTags];
  const megamixEmbedded = megamixArr.slice(0, 20); // includes Eurobeat at index 19
  const megamixManual = megamixArr.slice(20); // 95 manual -> 19 + 95 = 114 effective!

  // ---- Hand-placed Scenario Tracks (sorted to top by `added`) -------------
  const SPECIAL = [
    {
      id: N_BG + 14,
      path: "Music/Funkot/2015/放課後シグナル.flac",
      content_hash: "hash-signal-flac-001",
      title: "放課後シグナル (Funkot Remix)",
      artist: "ねこまたドライブ",
      dur: 301,
      fmt: "FLAC",
      folder: "Music/Funkot/2015",
      plays: 41,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix", "Pop", "Electronic"],
        year_candidates: [{ raw_key: "DATE", raw_value: "2015", semantic: "generic", rank: 1 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["日本人トラックメーカー", "2015夏頒布", "コール入り", "Pop"], // Pop => origin: "both"
        suppressed_auto_tags: ["Electronic"],
      },
    },
    {
      id: N_BG + 13,
      path: "Music/Backup/放課後シグナル_copy.flac",
      content_hash: "hash-signal-flac-001", // IDENTICAL content_hash copy! Shares manual record
      title: "放課後シグナル (Funkot Remix)",
      artist: "ねこまたドライブ",
      dur: 301,
      fmt: "FLAC",
      folder: "Music/Backup",
      plays: 41,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix", "Pop", "Electronic"],
        year_candidates: [{ raw_key: "DATE", raw_value: "2015", semantic: "generic", rank: 1 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: null, // shares hash-signal-flac-001
    },
    {
      id: N_BG + 12,
      path: "Music/Downloads/放課後シグナル.mp3",
      content_hash: "hash-signal-mp3-002",
      title: "放課後シグナル (Funkot Remix)",
      artist: "ねこまたドライブ",
      dur: 298,
      fmt: "MP3",
      folder: "Music/Downloads",
      plays: 3,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix"],
        year_candidates: [{ raw_key: "TDRC", raw_value: "2015-08-14", semantic: "recording", rank: 0 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["日本人トラックメーカー"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 11,
      path: "Music/Funkot/2015/星屑ラジオ体操第二.mp3",
      content_hash: "hash-hoshikuzu-003",
      title: "星屑ラジオ体操第二 〜真夜中のテレビ放送が終わったあとにだけ流れる幻の三番〜 (Funkot Remix)",
      artist: "電子レンジ部 feat. Sorahana",
      dur: 352,
      fmt: "MP3",
      folder: "Music/Funkot/2015",
      plays: 7,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix"],
        year_candidates: [{ raw_key: "TYER", raw_value: "2015", semantic: "recording", rank: 0 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: [
          "日本人トラックメーカー",
          "原曲がとても長いタイトルのアニメーション作品・第二期オープニング主題歌シリーズ",
          "ネタ曲",
        ],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 10,
      path: "Music/Funkot/2015/ノンストップ銀河メガミックス2015.flac",
      content_hash: "hash-megamix-004",
      title: "ノンストップ銀河メガミックス2015 (Full Length Bootleg)",
      artist: "三丁目サウンド",
      dur: 862,
      fmt: "FLAC",
      folder: "Music/Funkot/2015",
      plays: 29,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: megamixEmbedded,
        year_candidates: [{ raw_key: "DATE", raw_value: "2015", semantic: "generic", rank: 1 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: megamixManual,
        suppressed_auto_tags: ["Eurobeat"],
      },
    },
    {
      id: N_BG + 9,
      path: "Music/頒布CD/disc2/track07.wav",
      content_hash: "hash-track07-005",
      title: "track07",
      artist: "",
      dur: 233,
      fmt: "WAV",
      folder: "Music/頒布CD/disc2",
      plays: 1,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: true,
      embedded: {
        genres: ["Funkot", "アニソンremix"],
        year_candidates: [{ raw_key: "ICRD", raw_value: "2015", semantic: "recording", rank: 0 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["日本人トラックメーカー"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 8,
      path: "Music/Funkot/2015/微熱パレード.mp3",
      content_hash: "hash-binetsu-006",
      title: "微熱パレード (Bootleg)",
      artist: "鉄塔ガールズ",
      dur: 262,
      fmt: "MP3",
      folder: "Music/Funkot/2015",
      plays: 12,
      analyzed: true,
      funkot: true,
      missing: true,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix"],
        year_candidates: [{ raw_key: "TDRC", raw_value: "2015", semantic: "recording", rank: 0 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["日本人トラックメーカー"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 7,
      path: "Music/Funkot/2015/月面行進曲.mp3",
      content_hash: "hash-getsumen-007",
      title: "月面行進曲 (180 Mix)",
      artist: "夜行性ペンギン",
      dur: 274,
      fmt: "MP3",
      folder: "Music/Funkot/2015",
      plays: 18,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "アニソンremix"],
        year_candidates: [
          { raw_key: "TDRC", raw_value: "2015", semantic: "recording", rank: 0 },
          { raw_key: "TYER", raw_value: "2014", semantic: "recording", rank: 0 },
          { raw_key: "TORY", raw_value: "2012", semantic: "original", rank: 3 },
        ],
        metadata_status: "ready",
        diagnostics: ["recording candidates disagree: 2015 vs 2014"],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["日本人トラックメーカー", "疾走感"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 6,
      path: "Music/Remix/ネオン・リバイバル2015.mp3",
      content_hash: "hash-neon2015-008",
      title: "ネオン・リバイバル 2015 (Tribute Edit)",
      artist: "ゆうやけ回路",
      dur: 252,
      fmt: "MP3",
      folder: "Music/Remix",
      plays: 15,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "Eurobeat"],
        year_candidates: [{ raw_key: "TDRC", raw_value: "2021", semantic: "recording", rank: 0 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["2015", "日本人トラックメーカー"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 5,
      path: "Music/Funkot/未来電波プロトコル.flac",
      content_hash: "hash-mirai-009",
      title: "未来電波プロトコル (Extended)",
      artist: "ミラーボール商会",
      dur: 245,
      fmt: "FLAC",
      folder: "Music/Funkot",
      plays: 5,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Funkot", "Happy Hardcore"],
        year_candidates: [
          { raw_key: "TDRC", raw_value: "2099", semantic: "recording", rank: 0 },
          { raw_key: "DATE", raw_value: "abcd", semantic: "generic", rank: 1 },
          { raw_key: "RELEASEDATE", raw_value: "2018", semantic: "release", rank: 2 },
        ],
        metadata_status: "ready",
        diagnostics: ["recording year 2099 is in the future"],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["電波remix"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 4,
      path: "Music/Other/夕暮れアコースティック.m4a",
      content_hash: "hash-acoustic-010",
      title: "夕暮れアコースティック",
      artist: "そらまめ電機",
      dur: 214,
      fmt: "M4A",
      folder: "Music/Other",
      plays: 2,
      analyzed: true,
      funkot: false,
      missing: false,
      untitled: false,
      embedded: {
        genres: ["Pop"],
        year_candidates: [{ raw_key: "©day", raw_value: "2019", semantic: "release", rank: 2 }],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: ["アコースティック"],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 3,
      path: "Music/Demo/無題のスケッチ.wav",
      content_hash: "hash-sketch-011",
      title: "無題のスケッチ (Raw Demo)",
      artist: "灯台守",
      dur: 198,
      fmt: "WAV",
      folder: "Music/Demo",
      plays: 0,
      analyzed: true,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: [],
        year_candidates: [],
        metadata_status: "ready",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: [],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 2,
      path: "Music/Inbox/スキャン待機中の新着ミックス.mp3",
      content_hash: "hash-pending-auto-012",
      title: "スキャン待機中の新着ミックス",
      artist: "あめふらし工房",
      dur: 240,
      fmt: "MP3",
      folder: "Music/Inbox",
      plays: 0,
      analyzed: false,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: [],
        year_candidates: [],
        metadata_status: "pending",
        diagnostics: [],
      },
      manual: {
        year: { mode: "auto" },
        manual_additions: [],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG + 1,
      path: "Music/Inbox/年未設定固定の新着ミックス.mp3",
      content_hash: "hash-pending-unset-013",
      title: "年未設定固定の新着ミックス",
      artist: "あめふらし工房",
      dur: 242,
      fmt: "MP3",
      folder: "Music/Inbox",
      plays: 0,
      analyzed: false,
      funkot: true,
      missing: false,
      untitled: false,
      embedded: {
        genres: [],
        year_candidates: [],
        metadata_status: "pending",
        diagnostics: [],
      },
      manual: {
        year: { mode: "unset" },
        manual_additions: [],
        suppressed_auto_tags: [],
      },
    },
    {
      id: N_BG,
      path: "Music/Inbox/解析中トラック.mp3",
      content_hash: null, // Unresolved identity: tag editing must be disabled
      title: "解析中トラック (識別未確定)",
      artist: "あめふらし工房",
      dur: 210,
      fmt: "MP3",
      folder: "Music/Inbox",
      plays: 0,
      analyzed: false,
      funkot: false,
      missing: false,
      untitled: false,
      embedded: {
        genres: [],
        year_candidates: [],
        metadata_status: "pending",
        diagnostics: [],
      },
      manual: null,
    },
  ];

  for (let idx = SPECIAL.length - 1; idx >= 0; idx--) {
    const sp = SPECIAL[idx];
    const embedded = deepFreeze(sp.embedded);
    songs.unshift({
      id: sp.id,
      path: sp.path,
      content_hash: sp.content_hash,
      title: sp.title,
      artist: sp.artist,
      dur: sp.dur,
      fmt: sp.fmt,
      folder: sp.folder,
      plays: sp.plays,
      added: sp.id,
      analyzed: sp.analyzed,
      funkot: sp.funkot,
      missing: sp.missing,
      untitled: sp.untitled,
      embedded,
    });
    if (sp.manual && sp.content_hash) {
      initialManual.set(sp.content_hash, sp.manual);
    }
  }

  // Immutable baseline proof for all embedded metadata across the entire library
  const EMBEDDED_BASELINE = JSON.stringify(
    songs.map((s) => ({
      id: s.id,
      path: s.path,
      fmt: s.fmt,
      dur: s.dur,
      embedded: s.embedded,
    }))
  );

  // ---- Schema-2 MockTagService --------------------------------------------
  class MockTagService {
    constructor() {
      this.generation = 1;
      this.storeStatus = "ready"; // "ready" | "corrupt" | "unsupported_schema" | "io_error"
      this.nextFailure = null; // null | "persist_failed" | "busy" | "stale_revision" | "identity_changed"
      this.manualByHash = new Map();
      for (const [h, rec] of initialManual.entries()) {
        this.manualByHash.set(h, JSON.parse(JSON.stringify(rec)));
      }
      this.trackByPath = new Map(songs.map((s) => [s.path, s]));
      this.trackById = new Map(songs.map((s) => [s.id, s]));
    }

    get revision() {
      return `track-tags-v2:${this.generation}`;
    }

    buildTrackState(song) {
      const emb = song.embedded;
      const manual = song.content_hash
        ? (this.manualByHash.get(song.content_hash) || {
            year: { mode: "auto" },
            manual_additions: [],
            suppressed_auto_tags: [],
          })
        : { year: { mode: "auto" }, manual_additions: [], suppressed_auto_tags: [] };
      const yr = resolveYear(emb.year_candidates, CURRENT_YEAR);
      const autoYear = emb.metadata_status === "ready" ? yr.year : null;
      const effectiveTags = effectiveTagsList(emb.genres, manual);
      let effectiveYear = null;
      if (manual.year.mode === "set") effectiveYear = manual.year.value;
      else if (manual.year.mode === "auto") effectiveYear = autoYear;
      else effectiveYear = null;

      const effective = [];
      if (effectiveYear !== null) {
        effective.push({
          key: yearKey(effectiveYear),
          kind: "year",
          value: String(effectiveYear),
          origin: manual.year.mode === "set" ? "manual" : "embedded",
        });
      }
      for (const t of effectiveTags) effective.push(t);

      return {
        content_hash: song.content_hash,
        effective,
        manual: JSON.parse(JSON.stringify(manual)),
        auto_year: autoYear,
        year_status: yr.status,
        metadata_status: emb.metadata_status,
        candidates: emb.year_candidates,
        diagnostics: [...emb.diagnostics],
      };
    }

    listTrackTags() {
      const tracks = {};
      for (const song of songs) {
        tracks[song.path] = this.buildTrackState(song);
      }
      return {
        revision: this.revision,
        ready: this.storeStatus === "ready" || this.storeStatus === "missing",
        store_status: this.storeStatus,
        tracks,
      };
    }

    // Simulates an external background change (e.g. another tab/scan saving tags)
    bumpExternalRevision(path = null, extraTag = null) {
      this.generation += 1;
      if (path && extraTag) {
        const song = this.trackByPath.get(path);
        if (song && song.content_hash) {
          const rec = this.manualByHash.get(song.content_hash) || {
            year: { mode: "auto" },
            manual_additions: [],
            suppressed_auto_tags: [],
          };
          if (!rec.manual_additions.some((v) => asciiFold(v) === asciiFold(extraTag))) {
            rec.manual_additions.push(extraTag);
          }
          this.manualByHash.set(song.content_hash, rec);
        }
      }
      return this.revision;
    }

    // Simulates file replacement changing content_hash
    simulateIdentityChange(path) {
      const song = this.trackByPath.get(path);
      if (song && song.content_hash) {
        song.content_hash = song.content_hash + "-replaced";
      }
    }

    restoreIdentity(path, originalHash) {
      const song = this.trackByPath.get(path);
      if (song) song.content_hash = originalHash;
    }

    updateTrackTags(request) {
      if (this.storeStatus !== "ready" && this.storeStatus !== "missing") {
        throw { code: "store_read_only", message: "Tag store is read-only" };
      }
      if (this.nextFailure) {
        const code = this.nextFailure;
        this.nextFailure = null;
        if (code === "stale_revision") {
          this.bumpExternalRevision(request.targets?.[0]?.path, "別操作の保存");
        }
        throw { code, message: `Simulated error: ${code}` };
      }
      if (request.expected_revision !== this.revision) {
        throw { code: "stale_revision", message: "Expected revision does not match current revision" };
      }
      if (!request.targets || !request.targets.length) {
        throw { code: "invalid_input", message: "No targets specified" };
      }

      const hashes = [];
      for (const target of request.targets) {
        const song = this.trackByPath.get(target.path);
        if (!song || song.content_hash === null) {
          throw { code: "identity_unavailable", message: "Track identity is unavailable" };
        }
        if (song.content_hash !== target.expected_hash) {
          throw { code: "identity_changed", message: "Track content hash changed" };
        }
        hashes.push(song.content_hash);
      }

      const patch = request.patch || {};
      if (patch.year_change && patch.year_change.mode === "set") {
        const y = patch.year_change.value;
        if (!Number.isInteger(y) || y < 1000 || y > 9999) {
          throw { code: "invalid_input", message: "Year must be 1000..=9999" };
        }
      }

      const normAdd = [];
      for (const raw of patch.add || []) {
        const res = normalizeTag(raw);
        if (!res.ok) throw { code: "invalid_input", message: "Invalid tag value" };
        normAdd.push(res.value);
      }
      const normRemove = [];
      for (const raw of patch.remove || []) {
        const res = normalizeTag(raw);
        if (!res.ok) throw { code: "invalid_input", message: "Invalid tag value" };
        normRemove.push(res.value);
      }
      const addKeys = new Set(normAdd.map((v) => asciiFold(v)));
      for (const v of normRemove) {
        if (addKeys.has(asciiFold(v))) {
          throw { code: "invalid_input", message: "Cannot add and remove same tag in one patch" };
        }
      }

      // Deduplicate targets by content_hash (shared record semantics)
      const uniqueHashes = [...new Set(hashes)];
      const nextRecords = new Map();
      let changed = 0;

      for (const hash of uniqueHashes) {
        const prev = this.manualByHash.get(hash) || {
          year: { mode: "auto" },
          manual_additions: [],
          suppressed_auto_tags: [],
        };
        const beforeJson = JSON.stringify(prev);
        const after = {
          year: patch.year_change ? JSON.parse(JSON.stringify(patch.year_change)) : prev.year,
          manual_additions: [...prev.manual_additions],
          suppressed_auto_tags: [...prev.suppressed_auto_tags],
        };

        for (const rem of normRemove) {
          const k = asciiFold(rem);
          after.manual_additions = after.manual_additions.filter((t) => asciiFold(t) !== k);
          if (!after.suppressed_auto_tags.some((t) => asciiFold(t) === k)) {
            after.suppressed_auto_tags.push(rem);
          }
        }
        for (const addVal of normAdd) {
          const k = asciiFold(addVal);
          after.suppressed_auto_tags = after.suppressed_auto_tags.filter((t) => asciiFold(t) !== k);
          const idx = after.manual_additions.findIndex((t) => asciiFold(t) === k);
          if (idx >= 0) after.manual_additions[idx] = addVal;
          else after.manual_additions.push(addVal);
        }

        // Canonicalize & validate 128-tag effective limit against any song with this hash
        const sampleSong = songs.find((s) => s.content_hash === hash);
        const eff = effectiveTagsList(sampleSong ? sampleSong.embedded.genres : [], after);
        if (eff.length > MAX_TAGS || after.manual_additions.length > MAX_TAGS) {
          throw { code: "invalid_input", message: "Exceeds 128 tag limit" };
        }

        if (JSON.stringify(after) !== beforeJson) {
          changed += 1;
          nextRecords.set(hash, after);
        }
      }

      if (changed === 0) {
        // Explicit no-op: do NOT bump revision
        return {
          snapshot: this.listTrackTags(),
          changed: 0,
          no_op: uniqueHashes.length,
        };
      }

      for (const [hash, rec] of nextRecords.entries()) {
        this.manualByHash.set(hash, rec);
      }
      this.generation += 1;

      return {
        snapshot: this.listTrackTags(),
        changed,
        no_op: uniqueHashes.length - changed,
      };
    }

    verifyAudioFilesUntouched() {
      const current = JSON.stringify(
        songs.map((s) => ({
          id: s.id,
          path: s.path,
          fmt: s.fmt,
          dur: s.dur,
          embedded: s.embedded,
        }))
      );
      return {
        ok: current === EMBEDDED_BASELINE,
        totalTracks: songs.length,
      };
    }
  }

  // ---- Exact src/lib/tag-filter.ts semantics ------------------------------
  function buildTagIndex(rows, snapshot) {
    const tracks = new Map();
    const candidates = new Map();
    for (const row of rows) {
      const state = snapshot?.tracks?.[row.path] ?? null;
      const current = state !== null && state.content_hash !== null && state.content_hash === row.content_hash;
      const keys = new Set();
      if (current) {
        for (const tag of state.effective) keys.add(tag.key);
        for (const tag of state.effective) {
          const ex = candidates.get(tag.key);
          if (ex) {
            if (tag.value < ex.value) ex.value = tag.value;
            continue;
          }
          candidates.set(tag.key, { key: tag.key, kind: tag.kind, value: tag.value, count: 0 });
        }
        for (const k of keys) candidates.get(k).count += 1;
      }
      tracks.set(row.path, { keys, state: current ? state : null });
    }
    const kindOrder = { year: 0, tag: 1 };
    const sorted = [...candidates.values()].sort((a, b) => {
      const order = (kindOrder[a.kind] ?? 9) - (kindOrder[b.kind] ?? 9);
      if (order) return order;
      return a.kind === "year" ? Number(a.value) - Number(b.value) : a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
    });
    return { tracks, candidates: sorted };
  }

  function matchesTagFilter(index, path, filter) {
    const entry = index.tracks.get(path);
    if (!entry) return false;
    const selected = filter.keys;
    const tagMatch =
      selected.length === 0 ||
      (filter.mode === "all"
        ? selected.every((key) => entry.keys.has(key))
        : selected.some((key) => entry.keys.has(key)));
    if (!tagMatch) return false;
    if (!filter.yearUnset) return true;
    const state = entry.state;
    if (!state || state.effective.some((tag) => tag.kind === "year")) return false;
    return state.manual.year.mode === "unset" || state.metadata_status !== "pending";
  }

  function hasYearAndConflict(keys, mode, yearUnset) {
    const yearKeys = keys.filter((k) => k.startsWith("year:"));
    if (mode === "all" && yearKeys.length >= 2) return true;
    if (yearUnset && yearKeys.length >= 1 && (mode === "all" || yearKeys.length === keys.length)) {
      // If mode === "all" and yearUnset + any year:YYYY -> always 0.
      // If mode === "any" and ONLY year:YYYY keys exist + yearUnset -> Wait: yearUnset is ALWAYS AND!
      // Wait: if mode === "any" and keys === ["year:2015"] and yearUnset === true,
      // then tagMatch requires year:2015 AND yearUnset requires no year -> ALSO 0!
      return true;
    }
    if (yearUnset && yearKeys.length >= 1 && mode === "all") return true;
    return false;
  }

  // ---- Playlists (same structure as Overprint Liner) ----------------------
  const playlists = [
    { id: "queue", name: "再生待ち", ink: "blue", kind: "queue" },
    { id: "fri", name: "金曜の夜", ink: "teal", kind: "list" },
    { id: "work", name: "作業用 180", ink: "orange", kind: "list" },
    { id: "anison", name: "アニソン縛り 2015", ink: "violet", kind: "list" },
    { id: "fav", name: "お気に入り", ink: "pink", kind: "fav" },
  ];

  // Spelling variant cluster hints (kept strictly within unified tag kind)
  const VARIANT_HINTS = {
    "tag:アニソンremix": ["tag:anison remix", "tag:アニソンリミックス"],
    "tag:anison remix": ["tag:アニソンremix", "tag:アニソンリミックス"],
    "tag:アニソンリミックス": ["tag:アニソンremix", "tag:anison remix"],
  };

  window.FK = {
    CURRENT_YEAR,
    MAX_TAGS,
    MAX_SCALARS,
    songs,
    playlists,
    MockTagService,
    normalizeTag,
    asciiFold,
    tagKey,
    yearKey,
    parseYear,
    resolveYear,
    effectiveTagsList,
    buildTagIndex,
    matchesTagFilter,
    hasYearAndConflict,
    VARIANT_HINTS,
  };
})();

/* Synthetic library data for the Issue #198 interaction prototype. */
(function () {
  "use strict";

  function record(options) {
    return {
      embedded: options.embedded || [],
      added: options.added || [],
      suppressed: options.suppressed || [],
      autoYear: options.autoYear === undefined ? null : options.autoYear,
      year: options.year || { mode: "auto" },
      revision: options.revision || 12,
    };
  }

  function effectiveNames(value) {
    const key = tag => tag.trim().normalize("NFC").replace(/[A-Z]/g, c=>c.toLowerCase());
    const active = new Map(value.embedded.map(tag => [key(tag),tag]));
    value.suppressed.forEach(tag => active.delete(key(tag)));
    value.added.forEach(tag => { if (!active.has(key(tag))) active.set(key(tag),tag); });
    return Array.from(active.values()).sort((left,right) => left.localeCompare(right,"ja"));
  }

  function effectiveYear(value) {
    if (value.year.mode === "set") return value.year.value;
    if (value.year.mode === "unset") return null;
    return value.autoYear;
  }

  var japaneseMakers = ["Azumi Watanabe", "Kenta Isaka", "Maki Riku", "Hiroto Ebi", "Nami Ueda"];
  var tracks = [];
  var sharedPop = record({ embedded: ["Pop", "日本人トラックメーカー", "アニソンremix"], added: ["Pop"], autoYear: 2015 });
  var copyHash = "e4b7a1b2c3d4";
  var longTag = "Tokyo-to-Sapporo overnight radio relay, alternate broadcast master and reconstructed extended club arrangement";
  var massTags = Array.from({ length: 114 }, function (_, index) { return "Archive signal " + String(index + 1).padStart(3, "0"); });

  function add(title, artist, format, length, path, hash, value, options) {
    var item = {
      id: tracks.length,
      title: title,
      artist: artist,
      format: format,
      length: length,
      path: path,
      hash: hash,
      record: value,
      pending: Boolean(options && options.pending),
      diagnostic: (options && options.diagnostic) || "",
      candidates: (options && options.candidates) || [],
    };
    tracks.push(item);
    return item;
  }

  /* Curated opening rows exercise the complete search, detail, and edit flows. */
  add("Aoba Signal (TV edit)", "Azumi Watanabe", "FLAC", "03:41", "/music/aoba-signal.flac", copyHash, sharedPop, { candidates: ["2015", "2015-05-12"] });
  add("Aoba Signal (TV edit)", "Azumi Watanabe", "MP3", "03:41", "/music/copies/aoba-signal.mp3", "ff4fca98d731", record({ embedded: ["Pop", "日本人トラックメーカー", "アニソンremix"], added: ["Pop"], autoYear: 2015 }), { candidates: ["2015", "2015-05-12"] });
  add("Rerun / 2015", "Kenta Isaka", "MP3", "04:12", "/music/rerun-2015.mp3", "b02c1941", record({ embedded: ["2015", "アニソンremix"], added: ["日本人トラックメーカー"], autoYear: 2014 }), { candidates: ["2014"] });
  add("Uncatalogued cassette excerpt with a deliberately very long title", "Maki Riku", "WAV", "10:03", "/music/uncatalogued.wav", "7ff24c91", record({ embedded: [], added: [], autoYear: null }), { diagnostic: "missing" });
  add("Long-form tag atlas", "Nami Ueda", "FLAC", "07:58", "/music/tag-atlas.flac", "3e05a4ee", record({ embedded: massTags.concat(["Pop", longTag]), added: ["日本人トラックメーカー"], autoYear: 2015 }), { candidates: ["2015"] });
  add("Metadata is still arriving", "Hiroto Ebi", "M4A", "02:49", "/music/pending-auto.m4a", "ca0a9e12", record({ embedded: ["Pop"], autoYear: null }), { pending: true });
  add("Manual silence while metadata arrives", "Hiroto Ebi", "MP3", "03:07", "/music/pending-unset.mp3", "889aa4d5", record({ embedded: ["Pop", "Demo"], autoYear: null, year: { mode: "unset" } }), { pending: true });
  add("Impossible release date", "Nami Ueda", "OGG", "04:51", "/music/future.ogg", "a24b8d02", record({ embedded: ["Live"], autoYear: null }), { diagnostic: "future", candidates: ["2099-01-01"] });
  add("Two release histories", "Maki Riku", "FLAC", "05:20", "/music/conflict.flac", "760db983", record({ embedded: ["Archive"], autoYear: null }), { diagnostic: "conflict", candidates: ["2013", "2015"] });
  add("Broken year field", "Kenta Isaka", "MP3", "03:38", "/music/invalid.mp3", "2296a82d", record({ embedded: ["Pop"], autoYear: null }), { diagnostic: "invalid", candidates: ["20XV"] });
  add("Aoba Signal (TV edit)", "Azumi Watanabe", "FLAC", "03:41", "/music/archives/aoba-signal-lossless-copy.flac", copyHash, sharedPop, { candidates: ["2015", "2015-05-12"] });
  add("Nine switches at dawn", "渡辺あずみ", "FLAC", "08:14", "/music/nine-switches.flac", "3f972ce4", record({ embedded: ["Pop", "日本人トラックメーカー", "アニソンremix", "Dawn", "Live edit", "Square-wave bass", "Vocal cut", "2015", "Festival recording", "Rare press"], autoYear: 2015 }), { candidates: ["2015"] });
  add("", "", "MP3", "02:15", "/music/untitled-source.mp3", "99c70d3a", record({ embedded: ["アニソンremix", "アニメソンremix", "日本人トラックメーカー", "日本のトラックメーカー"], autoYear: 2015 }), { candidates: ["2015"] });
  add("Suppression ledger", "Maki Riku", "FLAC", "05:04", "/music/suppression-ledger.flac", "7b2e850c", record({ embedded: ["Pop", "First broadcast"], suppressed: ["First broadcast"], autoYear: 2015 }), { candidates: ["2015"] });
  add("Restored last value", "Maki Riku", "FLAC", "05:05", "/music/restored-last-value.flac", "4e5d7c22", record({ embedded: ["Pop", "First broadcast"], suppressed: ["First broadcast"], added: ["First broadcast"], autoYear: 2015 }), { candidates: ["2015"] });

  var lexicon = ["Pop", "House", "Field recording", "Night drive", "Vocaloid", "Drum break", "Anime edit", "Radio rip", "Game music", "Summer mix"];
  var titlePatterns = [
    "Neon ferry at 03:00", "雪解けのプラットフォーム", "Satellite postcard", "雨のアーケード", "Borrowed drum machine",
    "夏の海岸線", "Blue cassette archive", "夜行バスの窓", "Afterimage parade", "港のラジオ体操"
  ];
  for (var index = tracks.length; index < 20010; index += 1) {
    var tagNumber = index % 2400;
    var number = String(index).padStart(5, "0");
    var generatedTags = ["Tag " + String(tagNumber).padStart(4, "0"), lexicon[index % lexicon.length]];
    if (index % 37 === 0) generatedTags.push("日本人トラックメーカー");
    if (index % 41 === 0) generatedTags.push("アニソンremix");
    if (index % 197 === 0) generatedTags.push("2015");
    var generatedYear = 1995 + (index % 31);
    add(
      titlePatterns[index % titlePatterns.length] + " / " + number,
      japaneseMakers[index % japaneseMakers.length],
      index % 3 === 0 ? "FLAC" : index % 3 === 1 ? "MP3" : "M4A",
      "0" + (2 + index % 6) + ":" + String(index % 60).padStart(2, "0"),
      "/synthetic/library-" + number + "." + (index % 3 === 0 ? "flac" : index % 3 === 1 ? "mp3" : "m4a"),
      "synthetic-" + number,
      record({ embedded: generatedTags, added: index % 53 === 0 ? ["Personal favorite"] : [], autoYear: generatedYear }),
      index % 401 === 0 ? { pending: true } : {}
    );
  }

  window.allRows = tracks;
  window.names = function (row) { return effectiveNames(row.record); };
  window.year = function (row) { return row.pending && row.record.year.mode === "auto" ? null : effectiveYear(row.record); };
}());

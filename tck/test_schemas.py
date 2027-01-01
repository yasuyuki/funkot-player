"""spec/schemas accepts what the current formats produce and rejects near misses."""

import copy
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

from control import labeling_mode, transport
from fake_player import FakePlayer
from fake_tags import FakeTags
from json_schema import DRAFT, SCHEMA_DIR, Schema, SchemaError, ValidationError, parse
from tags import patch, publish, track

TRACK = {"content_hash": "h1", "preferred_path": "/music/a.mp3", "title": "A", "artist": "B"}
ITEM = {"entry_id": "i1", "path": "/music/a.mp3", "origin": "manual"}
NORMAL_CURRENT = {
    "playlist_id": None, "run_id": 0, "entry_id": None, "track_ref": TRACK,
    "origin": "normal", "queue_origin": "manual", "queue_item": ITEM,
}
PLAYLIST_CURRENT = {
    "playlist_id": "p1", "run_id": 1, "entry_id": "e1", "track_ref": TRACK,
    "origin": "playlist", "queue_origin": None, "queue_item": None,
}
PLAYBACK_STATE = {
    "schema_version": 1,
    "revision": 18446744073709551615,
    "queue": [{**ITEM, "entry_id": "i2", "origin": "automatic"}],
    "session": {"in_flight": [ITEM], "paused": True},
    "catalog": {
        "schema_version": 1, "revision": 1, "generation": 1, "next_id": 3, "active_id": "p1",
        "definitions": [
            {"id": "p1", "name": "Set", "revision": 1,
             "entries": [{"entry_id": "e1", "track": TRACK}]},
        ],
        "runs": {"p1": {"run_id": 1, "consumed": ["e1"], "failures": {"e1": "unreadable"}}},
        "current": NORMAL_CURRENT,
        "normal": {"items": [ITEM], "folder_pos": 0},
    },
    "settings": {
        "music_dir": None, "allow_non_funkot": True, "labeling_mode": False,
        "arrivals_baseline_done": True, "locale": "ja",
    },
}
TRACE = {
    "v": 1, "seq": 0, "run_id": "r1", "actor": "control", "ev": "accepted", "op": "play",
    "data": {},
}
LEDGER = {"entries": [{
    "req_id": "FP-UI-001", "test_id": "ui.example", "issue": 1,
    "removal_condition": "fixed", "reason": "example",
}]}
TRACK_TAGS = {
    "schema_version": 2,
    "generation": 18446744073709551615,
    "tracks": {
        "h1": {"year": {"mode": "set", "value": 2024},
               "manual_additions": ["R&B/Soul", "日本 語"],
               "suppressed_auto_tags": ["Pop"]},
        "h2": {"year": {"mode": "auto"}, "manual_additions": [], "suppressed_auto_tags": []},
        "h3": {"year": {"mode": "unset"}},
        "h4": {},
    },
}
HISTORY = {"h1": {"count": 4294967295, "last_played_ms": 1700000000123}}
PLAY = {"at_ms": 1700000000123, "hash": "h1", "origin": "manual"}
NOW_PLAYING = {"version": 1, "title": "曲\"名", "artist": "", "playing": True}
UI_DENSITY = {
    "schema_version": 1,
    "conditions": {
        "screens": ["library", "up_next"],
        "viewports": {"desktop": {"width": 1280, "height": 900, "input": "fine"},
                      "narrow": {"width": 412, "height": 915, "input": "coarse"}},
        "locales": ["en", "ja", "id"],
    },
    "control_min_size": {"fine": {"width": 28, "height": 28},
                         "coarse": {"width": 44, "height": 44}},
    "reachability": {"after_scrolling": "every_enabled_control",
                     "without_scrolling": ["play_pause", "next_track"]},
    "visible_rows": [{"screen": "library", "viewport": "narrow", "min_rows": 11}],
    "text_enlargement": {"scale_percent": 200, "clipping": "forbidden"},
    "truncation_exceptions": [{"screen": "library", "text": "track_title",
                               "full_text_in": "detail", "reason": "rows keep one height"}],
}
REMOVED = object()


def changed(value, path, replacement):
    """Copy value with the member at path replaced or removed."""
    result = copy.deepcopy(value)
    node = result
    for key in path[:-1]:
        node = node[key]
    if replacement is REMOVED:
        del node[path[-1]]
    else:
        node[path[-1]] = replacement
    return result


class SchemasTest(unittest.TestCase):
    def assert_near_misses(self, schema, value, changes):
        for path, replacement in changes:
            with self.subTest(path=path, replacement=replacement):
                with self.assertRaises(ValidationError):
                    schema.validate(changed(value, path, replacement))

    def test_every_schema_uses_supported_keywords(self):
        names = sorted(path.name.removesuffix(".schema.json") for path in SCHEMA_DIR.iterdir())
        self.assertTrue(names)
        for name in names:
            with self.subTest(name=name):
                Schema.load(name)
        with self.assertRaises(SchemaError):
            Schema({"$schema": DRAFT, "properties": {"a": {"multipleOf": 2}}})

    def test_size_keywords(self):
        for keyword, accepted, rejected in (
            ("maxLength", "ab", "abc"), ("minItems", [1, 1], [1]),
            ("minProperties", {"a": 1, "b": 1}, {"a": 1}),
        ):
            with self.subTest(keyword=keyword):
                schema = Schema({"$schema": DRAFT, keyword: 2})
                schema.validate(accepted)
                with self.assertRaises(ValidationError):
                    schema.validate(rejected)

    def test_ledger_accepts_only_the_five_requirement_areas(self):
        schema = Schema.load("xfail-ledger")
        for area in ("ORCH", "DATA", "AUD", "PLAT", "UI"):
            schema.validate(changed(LEDGER, ["entries", 0, "req_id"], f"FP-{area}-001"))
        self.assert_near_misses(schema, LEDGER, [
            (["entries", 0, "req_id"], req_id) for req_id in (
                "FP-UX-001", "FP-ui-001", "FP-UI-01", "FP-UI-0001", "FP-UI-001\n", "FP--001",
                "XFP-UI-001", "FP-UIPLAT-001")
        ])

    def test_control_steps(self):
        wire = Schema.load("tck-wire")
        frame = {"type": "req", "op": "control", "id": "1", "run_id": "r",
                 "command": {"kind": "transport", "action": "next", "origin": "notification"}}
        wire.validate(frame)
        for event in ("transition", "transition_ended", "ended"):
            wire.validate(dict(frame, command={"kind": "engine_event", "event": event}))
        wire.validate(dict(frame, command=labeling_mode(True)))
        wire.validate(dict(frame, command={"kind": "fault", "port": "render_lock_miss", "enabled": True}))
        wire.validate(dict(frame, command={"kind": "history", "action": "clear_log"}))
        wire.validate(dict(frame, command={"kind": "history", "action": "remove", "at_ms": 7}))
        self.assert_near_misses(wire, frame, [
            (["command"], {"kind": "engine_event", "event": "unknown"}),
            (["run_id"], ""), (["command", "origin"], "browser"),
            (["command", "action"], "unknown"), (["command", "extra"], True),
            (["command"], {"kind": "audio_pull", "frames": 0}),
            (["command"], {"kind": "fault", "port": "open", "enabled": 1}),
            (["command"], {"kind": "labeling_mode", "enabled": None}),
        ])

    def test_parser_refuses_ambiguous_json(self):
        for text in ('{"a": 1, "a": 2}', "NaN", "-Infinity", "{} {}", ""):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse(text)

    def test_playback_state_schema_rejects_near_misses(self):
        schema = Schema.load("playback-state")
        schema.validate(PLAYBACK_STATE)
        schema.validate(changed(PLAYBACK_STATE, ["catalog", "current"], PLAYLIST_CURRENT))
        schema.validate(changed(PLAYBACK_STATE, ["added_later"], 1))
        schema.validate({
            "schema_version": 1, "revision": 0, "queue": [], "session": {}, "settings": {},
            "catalog": {"schema_version": 1, "revision": 0, "generation": 0, "next_id": 1},
        })
        self.assert_near_misses(schema, PLAYBACK_STATE, [
            (["schema_version"], 2),
            (["schema_version"], True),
            (["revision"], -1),
            (["revision"], 18446744073709551616),
            (["queue"], REMOVED),
            (["queue", 0], "/music/a.mp3"),
            (["queue", 0, "entry_id"], " "),
            (["queue", 0, "origin"], "folder"),
            (["session", "in_flight", 0, "entry_id"], REMOVED),
            (["catalog", "schema_version"], 2),
            (["catalog", "definitions", 0, "entries", 0, "track", "content_hash"], ""),
            (["catalog", "runs", "p1", "failures", "e1"], 1),
            (["catalog", "current", "playlist_id"], "p1"),
            (["catalog", "current", "queue_item"], None),
            (["catalog", "current"], {**PLAYLIST_CURRENT, "queue_origin": "manual"}),
            (["catalog", "normal", "items", 0, "entry_id"], ""),
            (["settings", "allow_non_funkot"], None),
        ])

    def test_audio_wire_rejects_near_misses(self):
        schema = Schema.load("tck-wire")
        req = {"type": "req", "id": "1", "op": "pull", "frames": 17, "sample_rate": 48000,
               "samples": [0, 4294967295], "lock_miss": False, "paused": False}
        schema.validate(req)
        self.assert_near_misses(schema, req, [
            (["extra"], 0), (["frames"], 0), (["sample_rate"], -1), (["lock_miss"], 1),
            (["samples", 1], 4294967296), (["samples", 0], -1), (["op"], "seal"),
        ])

    def test_control_snapshot_rejects_near_misses(self):
        schema = Schema.load("tck-wire")
        with tempfile.TemporaryDirectory() as directory:
            player = FakePlayer(Path(directory), "none")
            player.execute(transport("start"))
            reply = {"type": "res", "id": "1", "ok": True, "outcome": "accepted", "error": None,
                     "dropped": 0, "snapshot": player.snapshot()}
        schema.validate(reply)
        self.assert_near_misses(schema, reply, [
            (["snapshot", "phase"], "buffering"), (["snapshot", "phase"], REMOVED),
            (["snapshot", "intent"], "paused"), (["snapshot", "output"], "asleep"),
            (["snapshot", "index"], -1), (["snapshot", "resume_owed"], REMOVED),
            (["snapshot", "render_lock_misses"], REMOVED), (["dropped"], -1),
            (["snapshot", "now_playing"], None), (["snapshot", "labeling", "next"], None),
            (["snapshot", "labeling", "start"], REMOVED),
            (["snapshot", "labeling", "start", "head_only_secs"], 0),
        ])

    def test_import_wire_rejects_near_misses(self):
        schema = Schema.load("tck-wire")
        req = {"type": "req", "id": "1", "op": "import",
               "command": {"kind": "stage", "id": "a", "name": "01.mp3", "text": "x"}}
        schema.validate(req)
        schema.validate({"type": "req", "id": "1", "op": "import", "command": {"kind": "take"}})
        self.assert_near_misses(schema, req, [
            (["command"], {"kind": "stage", "id": "a", "name": "01.mp3"}),
            (["command", "kind"], "share"),
            (["command", "extra"], True),
            (["run_id"], "r"),
        ])
        from fake_import import FakeImport
        reply = {"type": "res", "id": "1", "ok": True, **FakeImport("none").execute({"kind": "observe"})}
        schema.validate(reply)
        self.assert_near_misses(schema, reply, [
            (["result", "tracks"], -1), (["music"], []), (["staging"], {}),
            (["in_flight"], 1), (["error"], REMOVED),
        ])

    def test_tags_wire_rejects_near_misses(self):
        schema = Schema.load("tck-wire")
        target = {"path": "a.mp3", "expected_hash": "h1"}
        edit = {"type": "req", "id": "1", "op": "tags", "command": {
            "kind": "edit", "targets": [target], "expected_revision": "r",
            "patch": patch(2024, add=[" x "], remove=["y"])}}
        schema.validate(edit)
        # A SUT refuses these itself, so they must reach it.
        for change in (patch(999), patch(add=["", "a" * 129]), patch()):
            schema.validate(changed(edit, ["command", "patch"], change))
        self.assert_near_misses(schema, edit, [
            (["command", "patch", "year_change"], {"mode": "set"}),
            (["command", "patch", "year_change"], None), (["command", "patch", "add"], None),
            (["command", "patch", "tags"], []), (["command", "expected_revision"], REMOVED),
            (["command", "targets", 0, "path"], "../a.mp3"), (["run_id"], "r"),
            (["command"], {"kind": "fault", "step": "open"}),
            (["command"], {"kind": "write", "file": "library.json", "text": ""}),
            (["command"], publish(track("a.mp3", "", metadata="ready"))),
            (["command"], publish(track("a.mp3", "h1", metadata="stale"))),
            (["command"], publish(track("a.mp3", "h1", years=[("encoded", "2024")]))),
        ])
        player = FakeTags("none")
        reply = {"type": "res", "id": "1", "ok": True, **player.execute(
            publish(track("a.mp3", "h1", ["Pop"], [("recording", "2024")])))}
        schema.validate(reply)
        shown = ["snapshot", "tracks", "a.mp3"]
        schema.validate(changed(reply, shown + ["candidates"], []))
        self.assert_near_misses(schema, reply, [
            (["error"], "conflict"), (["error"], REMOVED), (["changed"], -1),
            (["files"], {"track-tags.json": None}), (["music"], REMOVED),
            (["snapshot", "store_status"], "read_only"), (["snapshot", "ready"], REMOVED),
            (shown + ["effective", 0, "origin"], "user"), (shown + ["effective", 0, "kind"], "genre"),
            (shown + ["year_status"], "ready"), (shown + ["manual"], REMOVED),
        ])

    def test_now_playing_wire_rejects_near_misses(self):
        schema = Schema.load("tck-wire")
        request = {"type": "req", "id": "1", "op": "now_playing",
                   "query": {"kind": "request", "port": 1, "bytes": [0, 255]}}
        schema.validate(request)
        metadata = {"kind": "metadata", "path": "a.wav", "title": None, "artist": ""}
        for query in (metadata, {"kind": "port", "setting": None}, {"kind": "port", "setting": ""}):
            schema.validate(changed(request, ["query"], query))
        self.assert_near_misses(schema, request, [
            (["query", "port"], 0), (["query", "port"], 65536), (["query", "bytes", 0], 256),
            (["query", "bytes"], "GET"), (["query", "kind"], "socket"), (["run_id"], "r"),
            (["query"], {"kind": "port", "setting": 1}),
            (["query"], changed(metadata, ["title"], REMOVED)),
        ])
        reply = {"type": "res", "id": "1", "ok": True, "result": {"status": 200}}
        schema.validate(reply)
        for result in ({"title": "", "artist": ""}, {"listen": None}, {"listen": "127.0.0.1:1"}):
            schema.validate(changed(reply, ["result"], result))
        self.assert_near_misses(schema, reply, [
            (["result", "status"], 500), (["result"], {}), (["result"], {"title": "a"}),
            (["result"], {"listen": None, "status": 200}),
        ])

    def test_trace_envelope_schema_rejects_near_misses(self):
        schema = Schema.load("trace-envelope")
        schema.validate(TRACE)
        self.assert_near_misses(schema, TRACE, [
            (["v"], 2), (["seq"], -1), (["seq"], 0.5), (["run_id"], ""), (["actor"], "session"),
            (["ev"], "accepted\n"), (["op"], REMOVED), (["data"], []), (["time"], 1),
        ])

    def test_track_tags_schema_rejects_near_misses(self):
        schema = Schema.load("track-tags")
        schema.validate(TRACK_TAGS)
        schema.validate({"schema_version": 2})
        schema.validate(changed(TRACK_TAGS, ["added_later"], 1))
        tag = ["tracks", "h1", "manual_additions", 0]
        for text in ("a", "a" * 128, "🎵" * 128, "a\u3000b"):
            schema.validate(changed(TRACK_TAGS, tag, text))
        year = ["tracks", "h1", "year"]
        self.assert_near_misses(schema, TRACK_TAGS, [
            (["schema_version"], 1), (["schema_version"], 3), (["schema_version"], REMOVED),
            (["generation"], -1), (["generation"], 18446744073709551616),
            (["tracks"], []), (["tracks", "h4"], None),
            (year, None), (year, 2024), (year + ["mode"], "manual"), (year + ["mode"], REMOVED),
            (year + ["value"], REMOVED), (year + ["value"], 999), (year + ["value"], 10000),
            (year + ["value"], "2024"),
            (["tracks", "h1", "manual_additions"], None),
            (["tracks", "h1", "suppressed_auto_tags", 0], " Pop"),
            # The tag form of schema version 1.
            (tag, {"kind": "genre", "value": "Pop"}),
            *((tag, text) for text in
              ("", " ", "a ", "\u3000a", "a\u00a0", "a\nb", "a\n", "a\u0085b", "a" * 129)),
        ])

    def test_history_schema_rejects_near_misses(self):
        schema = Schema.load("history")
        schema.validate(HISTORY)
        schema.validate({})
        schema.validate(changed(HISTORY, ["h1", "added_later"], 1))
        self.assert_near_misses(schema, HISTORY, [
            (["h1"], 1), (["h1", "count"], REMOVED), (["h1", "count"], -1),
            (["h1", "count"], 4294967296), (["h1", "count"], 1.5),
            (["h1", "last_played_ms"], REMOVED), (["h1", "last_played_ms"], "2026-01-01"),
            (["h1", "last_played_ms"], 18446744073709551616),
        ])
        with self.assertRaises(ValidationError):
            schema.validate([])

    def test_play_log_schema_rejects_near_misses(self):
        schema = Schema.load("play-log")
        schema.validate(PLAY)
        for origin in ("automatic", REMOVED):
            schema.validate(changed(PLAY, ["origin"], origin))
        schema.validate(changed(PLAY, ["added_later"], 1))
        self.assert_near_misses(schema, PLAY, [
            (["at_ms"], REMOVED), (["at_ms"], -1), (["at_ms"], "1"),
            (["at_ms"], 18446744073709551616), (["hash"], REMOVED), (["hash"], None),
            (["origin"], "playlist"), (["origin"], "Manual"), (["origin"], None),
        ])

    def test_now_playing_schema_rejects_near_misses(self):
        schema = Schema.load("now-playing")
        schema.validate(NOW_PLAYING)
        schema.validate({"version": 1, "title": "", "artist": "", "playing": False})
        self.assert_near_misses(schema, NOW_PLAYING, [
            (["version"], 2), (["version"], True), (["version"], REMOVED),
            (["title"], None), (["title"], REMOVED), (["artist"], None), (["artist"], REMOVED),
            (["playing"], "true"), (["playing"], REMOVED), (["path"], "/music/a.mp3"),
        ])

    def test_ui_density_schema_rejects_near_misses(self):
        schema = Schema.load("ui-density")
        schema.validate(UI_DENSITY)
        schema.validate(changed(UI_DENSITY, ["truncation_exceptions"], []))
        exception = UI_DENSITY["truncation_exceptions"][0]
        self.assert_near_misses(schema, UI_DENSITY, [
            *(([name], REMOVED) for name in UI_DENSITY),
            (["schema_version"], 2), (["framework"], "svelte"),
            (["conditions", "screens"], []), (["conditions", "screens"], ["library", "library"]),
            (["conditions", "viewports"], {}),
            (["conditions", "viewports", "narrow", "input"], "pen"),
            (["conditions", "viewports", "narrow", "width"], 0),
            (["conditions", "locales"], []), (["conditions", "locales", 0], "English"),
            (["control_min_size", "coarse"], REMOVED),
            (["control_min_size", "fine", "height"], 0),
            (["reachability", "after_scrolling"], "most_controls"),
            (["reachability", "without_scrolling"], []),
            (["visible_rows"], []), (["visible_rows", 0, "min_rows"], 0),
            (["visible_rows", 0, "viewport"], REMOVED),
            (["visible_rows", 0, "screen"], "section.library"),
            (["text_enlargement", "scale_percent"], 199),
            (["text_enlargement", "clipping"], "allowed"),
            (["truncation_exceptions", 0, "text"], ".title-text"),
            (["truncation_exceptions", 0, "full_text_in"], "nowhere"),
            (["truncation_exceptions", 0, "reason"], " "),
            (["truncation_exceptions"], [exception, exception]),
        ])

    def test_ui_density_spec_matches_schema(self):
        schema = Schema.load("ui-density")
        path = Path(__file__).resolve().parents[1] / "spec" / "ui-density.json"
        schema.validate(parse(path.read_text(encoding="utf-8")))
        data = parse(path.read_text(encoding="utf-8"))
        self.assertEqual(data["conditions"]["screens"], ["library", "detail", "tag_editor", "up_next"])
        self.assertEqual(data["conditions"]["locales"], ["en", "ja", "id"])
        self.assertEqual(data["text_enlargement"]["scale_percent"], 200)


if __name__ == "__main__":
    unittest.main()

"""spec/schemas accepts what the current formats produce and rejects near misses."""

import copy
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

from control import transport
from fake_player import FakePlayer
from json_schema import DRAFT, SCHEMA_DIR, Schema, SchemaError, ValidationError, parse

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

    def test_control_steps(self):
        wire = Schema.load("tck-wire")
        frame = {"type": "req", "op": "control", "id": "1", "run_id": "r",
                 "command": {"kind": "transport", "action": "next", "origin": "notification"}}
        wire.validate(frame)
        for event in ("transition", "transition_ended", "ended"):
            wire.validate(dict(frame, command={"kind": "engine_event", "event": event}))
        wire.validate(dict(frame, command={"kind": "fault", "port": "render_lock_miss", "enabled": True}))
        self.assert_near_misses(wire, frame, [
            (["command"], {"kind": "engine_event", "event": "unknown"}),
            (["run_id"], ""), (["command", "origin"], "browser"),
            (["command", "action"], "unknown"), (["command", "extra"], True),
            (["command"], {"kind": "audio_pull", "frames": 0}),
            (["command"], {"kind": "fault", "port": "open", "enabled": 1}),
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
        ])

    def test_trace_envelope_schema_rejects_near_misses(self):
        schema = Schema.load("trace-envelope")
        schema.validate(TRACE)
        self.assert_near_misses(schema, TRACE, [
            (["v"], 2), (["seq"], -1), (["seq"], 0.5), (["run_id"], ""), (["actor"], "session"),
            (["ev"], "accepted\n"), (["op"], REMOVED), (["data"], []), (["time"], 1),
        ])


if __name__ == "__main__":
    unittest.main()

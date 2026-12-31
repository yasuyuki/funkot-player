"""The conformance tests. Each one drives a fresh SUT process.

AEL pins the body of every test_* function in .ael/ael.pins.
"""

import json
import struct
from pathlib import Path
from dataclasses import dataclass
from typing import Callable

from json_schema import Schema, ValidationError
from sut import SPEC_EDITION, WIRE, WIRE_VERSION, ConformanceFailure


@dataclass(frozen=True)
class Case:
    test_id: str
    req_id: str
    run: Callable


def _expect(reply, definition):
    try:
        WIRE.validate(reply, definition)
    except ValidationError as error:
        raise ConformanceFailure(f"expected {definition}, got {reply}: {error}") from error


def _handshake(sut):
    reply = sut.request("handshake", wire_version=WIRE_VERSION)
    _expect(reply, "handshake_ok")
    return reply


def test_handshake_declares_the_edition(sut):
    reply = _handshake(sut)
    if reply["spec_edition"] != SPEC_EDITION:
        raise ConformanceFailure(f"spec_edition is {reply['spec_edition']}, not {SPEC_EDITION}")


def test_unsupported_wire_version_is_refused(sut):
    reply = sut.request("handshake", wire_version=WIRE_VERSION + 1)
    _expect(reply, "unsupported_version_res")


def test_shutdown_ends_the_process(sut):
    _handshake(sut)
    _expect(sut.request("shutdown"), "shutdown_ok")
    sut.expect_exit()


def _audio(sut):
    if "audio" not in _handshake(sut)["capabilities"]:
        raise ConformanceFailure("missing audio capability")
    return json.loads(Path(__file__).with_name("audio.json").read_text(encoding="utf-8"))


def test_seal_bits(sut):
    vectors = _audio(sut)["seal"]
    reply = sut.request("seal", samples=[v["input"] for v in vectors])
    _expect(reply, "seal_ok")
    if reply["samples"] != [v["expected"] for v in vectors]:
        raise ConformanceFailure("seal changed an in-range bit or failed to bound a sample")


def _pull(sut, rate, frames, pairs, *, lock_miss=False, paused=False):
    samples = [bit for pair in pairs for bit in pair]
    reply = sut.request("pull", samples=samples, sample_rate=rate, frames=frames,
                        lock_miss=lock_miss, paused=paused)
    _expect(reply, "pull_ok")
    count = (len(pairs) + frames - 1) // frames if lock_miss else 0
    if (reply["render_lock_misses"] != count
            or reply["render_lock_missed_frames"] != (len(pairs) if lock_miss else 0)
            or reply["events_dropped"]):
        raise ConformanceFailure("incorrect lock miss or dropped event count")
    bits = reply["samples"]
    if len(bits) != len(samples) or any((x & 0x7fffffff) > 0x3f800000 for x in bits):
        raise ConformanceFailure("wrong buffer length or unsafe output")
    return [bits[i:i+2] for i in range(0, len(bits), 2)]


def test_render_envelopes(sut):
    v = _audio(sut)["pull"]
    rate = v["sample_rate"]
    silence = [[0, 0]] * v["leading_silence"]
    source = (silence + [v["tone"]] * len(v["fade"]) + v["unity"] + v["invalid"]
              + [v["over"]] + [v["release"]] * rate)
    prefix = (silence + v["fade"] + v["unity"] + [[0, 0]] * len(v["invalid"])
              + [v["limited"]])
    reference = None
    for frames in v["block_frames"]:
        actual = _pull(sut, rate, frames, source)
        if actual[:-rate] != prefix:
            raise ConformanceFailure(f"fade, unity, stereo silence or attack failed at {frames} frames")
        if reference is not None and actual != reference:
            raise ConformanceFailure("output depends on callback length")
        reference = actual
        # The quiet probe has ratio -2:1. Gain must rise from 1/2 to exactly
        # unity at one second, without prescribing a particular release curve.
        previous = 0.25
        for left, right in actual[-rate:]:
            l, r = struct.unpack(">ff", struct.pack(">II", left, right))
            if not previous < l <= 0.5 or l != -2 * r:
                raise ConformanceFailure("release lost stereo linkage or stopped early")
            previous = l
        if actual[-1] != v["release"]:
            raise ConformanceFailure("gain did not reach unity in one second")


def test_early_return(sut):
    v = _audio(sut)["pull"]
    pairs = (v["invalid"] + [v["over"]]) * 5
    for miss in (False, True):
        actual = _pull(sut, v["sample_rate"], 17, pairs, lock_miss=miss, paused=not miss)
        if actual != [[0, 0]] * len(pairs):
            raise ConformanceFailure("an early return left audible output")


def _persistence(sut):
    if "persistence" not in _handshake(sut)["capabilities"]:
        raise ConformanceFailure("missing persistence capability")


def test_progress(sut):
    _persistence(sut)
    vectors = json.loads(Path(__file__).with_name("persistence_progress.json").read_text(encoding="utf-8"))
    reply = sut.request("progress", inputs=[v["input"] for v in vectors])
    _expect(reply, "progress_ok")
    if len(reply["results"]) != len(vectors):
        raise ConformanceFailure("missing decision results")
    for vector, result in zip(vectors, reply["results"]):
        if json.dumps(result) != json.dumps(vector["expected"]):
            raise ConformanceFailure(f"{vector['input']} yielded {result}, expected {vector['expected']}")


class DefectObserved(ConformanceFailure):
    """A behavioral mismatch, distinct from SUT crashes or protocol errors."""


def _fixtures(sut, *names):
    _persistence(sut)
    fixtures = json.loads(Path(__file__).with_name("persistence.json").read_text(encoding="utf-8"))
    for name in names:
        fixture = fixtures[name]
        reply = sut.request("persistence", scenario=name, files=fixture["files"])
        _expect(reply, "persistence_ok")
        observed = reply["observed"]
        expected = fixture["expected"]
        if observed.keys() != expected.keys():
            raise ConformanceFailure(f"{name} returned incomplete observations {observed}")
        if name == "session" and observed["failed"] is not True:
            raise ConformanceFailure("the injected session save failure was not reported")
        if json.dumps(observed, sort_keys=True) != json.dumps(expected, sort_keys=True):
            raise DefectObserved(f"{name} yielded {observed}, expected {expected}")


def test_migration(sut):
    _fixtures(sut, "migration")


def test_conflict(sut):
    _fixtures(sut, "choose_queue", "choose_catalog")


def test_corruption(sut):
    _fixtures(sut, "malformed", "legacy_corrupt", "missing", "duplicate", "invalid",
              "future", "old", "read_io")


def test_interruption(sut):
    _fixtures(sut, *(f"{action}_{fault}" for action in ("migration", "save")
                     for fault in ("partial", "rename", "crash_before", "crash_after")))


def test_exclusive_lock(sut):
    _fixtures(sut, "lock")


def test_corrupt_maps(sut):
    _fixtures(sut, "maps")


def test_feedback(sut):
    _fixtures(sut, "feedback")


def test_unsaved_session(sut):
    _fixtures(sut, "session")


def test_control_trace(sut):
    if "control" not in _handshake(sut)["capabilities"]:
        raise ConformanceFailure("missing control capability")
    schema = Schema.load("trace-envelope")
    seq = 0

    def step(kind, expected, outcome="accepted", **fields):
        nonlocal seq
        command = {"kind": kind, **fields}
        reply = sut.request("control", run_id="smoke", command=command)
        _expect(reply, "control_ok")
        events = [event["data"] for event in sut.events if event["ev"] == "trace"]
        if not events or reply["dropped"]:
            raise ConformanceFailure("missing or dropped trace")
        for trace in events:
            try:
                schema.validate(trace)
            except ValidationError as error:
                raise ConformanceFailure(f"invalid trace: {error}") from error
            if (trace["seq"] != seq + 1 or trace["run_id"] != "smoke"
                    or trace["op"] != fields.get("action", kind)
                    or trace["data"].get("dropped") != 0):
                raise ConformanceFailure("trace order, identity or loss")
            seq += 1
        observed = reply["snapshot"]
        if (reply["outcome"] != outcome or trace["ev"] != outcome
                or trace["data"].get("command") != command
                or trace["data"].get("snapshot") != observed
                or any(observed.get(k) != v for k, v in expected.items())):
            raise ConformanceFailure(f"unexpected control result for {command}: {reply}")

    step("observe", {"phase": "idle"}, "snapshot")
    step("transport", {"phase": "starting"}, action="start", origin="app")
    step("audio_pull", {"phase": "playing", "main_frames": 64, "plays": 1}, frames=64)
    step("transport", {"phase": "paused"}, action="pause", origin="session")
    step("transport", {"phase": "paused"}, action="pause", origin="notification")
    step("transport", {"audition": "auditioning"}, action="audition", origin="app")
    step("audio_pull", {"main_frames": 64, "main_polls": 1, "plays": 1,
                        "audition_frames": 32}, frames=32)
    step("transport", {"phase": "playing", "audition": "idle"},
         action="resume_autodj", origin="app")
    step("media_session", {"resume_owed": True}, event="interruption_began")
    step("media_session", {"phase": "playing", "resume_owed": False}, event="interruption_ended")
    step("switch_source", {"source": 7}, source=7)
    step("fault", {}, port="persistence", enabled=True)
    step("switch_source", {"source": 7}, "rejected", source=8)
    step("crash_restart", {"phase": "idle", "source": 7, "plays": 1}, "crashed")


CASES = (
    Case("control.trace", "FP-ORCH-002", test_control_trace),
    Case("wire.handshake", "FP-PLAT-003", test_handshake_declares_the_edition),
    Case("wire.unsupported_version", "FP-PLAT-003", test_unsupported_wire_version_is_refused),
    Case("wire.shutdown", "FP-PLAT-003", test_shutdown_ends_the_process),
    Case("audio.seal", "FP-AUD-001", test_seal_bits),
    Case("audio.render", "FP-AUD-002", test_render_envelopes),
    Case("audio.early_return", "FP-AUD-003", test_early_return),
    Case("persistence.progress", "FP-ORCH-009", test_progress),
    Case("persistence.migration", "FP-DATA-003", test_migration),
    Case("persistence.conflict", "FP-DATA-004", test_conflict),
    Case("persistence.corruption", "FP-DATA-005", test_corruption),
    Case("persistence.interruption", "FP-DATA-007", test_interruption),
    Case("persistence.lock", "FP-DATA-008", test_exclusive_lock),
    Case("persistence.maps", "FP-DATA-006", test_corrupt_maps),
    Case("persistence.feedback", "FP-DATA-009", test_feedback),
    Case("persistence.session", "FP-DATA-002", test_unsaved_session),
)

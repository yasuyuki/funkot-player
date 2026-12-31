"""The conformance tests. Each one drives a fresh SUT process.

AEL pins the body of every test_* function in .ael/ael.pins.
"""

import json
import struct
from pathlib import Path
from dataclasses import dataclass
from typing import Callable

from json_schema import ValidationError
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


CASES = (
    Case("wire.handshake", "FP-PLAT-003", test_handshake_declares_the_edition),
    Case("wire.unsupported_version", "FP-PLAT-003", test_unsupported_wire_version_is_refused),
    Case("wire.shutdown", "FP-PLAT-003", test_shutdown_ends_the_process),
    Case("audio.seal", "FP-AUD-001", test_seal_bits),
    Case("audio.render", "FP-AUD-002", test_render_envelopes),
    Case("audio.early_return", "FP-AUD-003", test_early_return),
)

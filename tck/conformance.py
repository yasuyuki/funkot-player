"""The conformance tests. Each one drives a fresh SUT process.

AEL pins the body of every test_* function in .ael/ael.pins.
"""

import json
import struct
from pathlib import Path
from dataclasses import dataclass
from typing import Callable, Optional

from control import (
    CRASH, HARMLESS_ERRORS, OBSERVE, SLEEP, Driver, advance, audio_error, engine_event, fault,
    focus, history, library, pull, switch_source, transport,
)
from json_schema import ValidationError
from sut import SPEC_EDITION, WIRE, WIRE_VERSION, ConformanceFailure


@dataclass(frozen=True)
class Case:
    test_id: str
    req_id: str
    run: Callable
    capability: Optional[str] = None  # The optional capability that the test needs.

    def __post_init__(self):
        # A misspelt name would skip the test for every SUT.
        if self.capability is not None:
            WIRE.validate(self.capability, "optional_capability")

    def execute(self, sut):
        """Run the test, or raise CapabilityNotDeclared when the SUT leaves the feature out."""
        if self.capability and self.capability not in _handshake(sut)["capabilities"]:
            raise CapabilityNotDeclared(f"the SUT does not declare {self.capability}")
        self.run(sut)


class CapabilityNotDeclared(Exception):
    """The test does not apply to this SUT."""


def _expect(reply, definition):
    try:
        WIRE.validate(reply, definition)
    except ValidationError as error:
        raise ConformanceFailure(f"expected {definition}, got {reply}: {error}") from error


def _handshake(sut):
    """Return the declaration of the SUT. Only the first call in a process sends the req."""
    if sut.declaration is None:
        reply = sut.request("handshake", wire_version=WIRE_VERSION)
        _expect(reply, "handshake_ok")
        sut.declaration = reply
    return sut.declaration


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


def control_driver(sut, run_id="run"):
    if "control" not in _handshake(sut)["capabilities"]:
        raise ConformanceFailure("missing control capability")
    return Driver(sut, run_id)


def _expect_state(what, snapshot, **expected):
    """Report a broken rule of the player, which the ledger can list."""
    observed = {name: snapshot.get(name) for name in expected}
    if observed != expected:
        raise DefectObserved(f"{what}: {observed}, expected {expected}")


def test_control_trace(sut):
    d = control_driver(sut)
    d.step(OBSERVE, "snapshot", phase="idle")
    d.step(transport("start"), phase="starting")
    d.step(pull(), phase="playing", main_frames=64, plays=1)
    d.step(transport("pause", "session"), phase="paused")
    d.step(transport("pause", "notification"), phase="paused")
    main_polls = d.snapshot["main_polls"]
    d.step(transport("audition"), audition="auditioning")
    d.step(pull(32), main_frames=64, main_polls=main_polls, plays=1, audition_frames=32)
    d.step(transport("resume_autodj"), phase="playing", audition="idle")
    d.step(focus("interruption_began"), resume_owed=True)
    d.step(focus("interruption_ended"), phase="playing", resume_owed=False)
    d.step(switch_source(7), source=7)
    d.step(fault("persistence"))
    d.step(switch_source(8), "rejected", source=7)
    d.step(CRASH, "crashed", phase="idle", source=7, plays=1)


def test_phase(sut):
    d = control_driver(sut)
    d.step(OBSERVE, "snapshot", phase="idle", intent="ended", audition="idle")
    # A start that fails before the output opens can be tried again.
    d.step(fault("media_files"))
    d.step(transport("start"), "rejected", phase="idle")
    d.step(fault("media_files", False))
    d.step(transport("start"), phase="starting", intent="playing")
    d.step(transport("start"), "rejected", phase="starting")
    d.step(pull(), phase="playing", output="running")
    d.step(fault("stall"))
    d.step(pull(), phase="stalled", intent="playing")
    d.step(fault("stall", False))
    d.step(pull(), phase="playing")
    d.step(transport("pause"), phase="paused", intent="user_paused", pause_reason="user")
    d.step(transport("resume"), intent="playing", pause_reason=None)
    d.step(pull(), phase="playing")
    d.step(engine_event("ended"), phase="paused", intent="ended", finished=True)
    d.step(transport("play"), intent="playing", finished=False)
    d.step(pull(), phase="playing")
    d.step(fault("open"))
    d.step(advance(4000), None, phase="disconnected", intent="playing")
    d.step(transport("pause"), phase="disconnected", intent="user_paused")
    d.step(CRASH, "crashed", phase="idle", intent="ended")
    d.step(fault("open"))
    d.step(transport("start"), None, phase="failed")
    d.step(transport("play"), "rejected", phase="failed")


def test_transport(sut):
    d = control_driver(sut)
    for action in ("pause", "resume", "toggle"):
        d.step(transport(action), "rejected", phase="idle")
    d.play()
    for origin in ("app", "session", "notification"):
        # The second command of each pair changes nothing and is still accepted and traced.
        for action in ("pause", "pause"):
            d.step(transport(action, origin), phase="paused", intent="user_paused")
        d.step(pull(), phase="paused", silent=True)
        for action in ("play", "resume"):
            d.step(transport(action, origin), intent="playing")
        d.step(pull(), phase="playing", silent=False)
        d.step(transport("toggle", origin), phase="paused", intent="user_paused")
        d.step(transport("toggle", origin), intent="playing")
        d.step(pull(), phase="playing")


def test_manual_next(sut):
    d = control_driver(sut)
    d.step(transport("next"), "discarded", pending=False, in_flight=False)
    d.play()
    for origin in ("app", "session", "notification"):
        index, now = d.snapshot["index"], d.snapshot["now"]
        d.step(transport("next", origin), "sent", index=index, in_flight=True)
        d.step(transport("next", origin), "ignored", index=index)
        d.step(pull(), index=index + 1, in_flight=False, pending=False, phase="playing")
        if d.snapshot["now"] == now:
            raise ConformanceFailure("the displayed item did not follow Next")
        d.step(pull(), index=index + 1)
    # While the loader is busy, the next item never becomes ready.
    d.step(fault("execution"))
    d.step(transport("next"), "sent")
    d.step(pull(), index=index + 2)
    d.step(transport("next"), "waiting", index=index + 2, pending=True)
    d.step(transport("next"), "ignored", index=index + 2)
    d.step(pull(), index=index + 2, pending=True)
    d.step(fault("execution", False))
    d.step(pull())
    d.step(pull(), index=index + 3, pending=False, in_flight=False)
    d.step(pull(), index=index + 3)


def test_manual_next_while_paused(sut):
    d = control_driver(sut)
    d.play()
    d.step(transport("pause"), phase="paused")
    # The old item is still fading out.
    d.step(transport("next"), "waiting", index=0, intent="user_paused")
    d.step(transport("next"), "ignored", index=0)
    d.step(pull(), index=1, pending=False, in_flight=False, intent="user_paused", phase="paused")
    d.step(transport("next", "notification"), "sent", index=2, phase="paused",
           intent="user_paused", pending=False, in_flight=False)
    d.step(pull(), index=2, phase="paused", silent=True)
    d.step(transport("play"), index=2, intent="playing")
    d.step(pull(), index=2, phase="playing")


def test_manual_next_without_output(sut):
    d = control_driver(sut)
    d.play()
    d.step(fault("open"))
    d.step(advance(4000), None, phase="disconnected")
    d.step(transport("next"), "discarded", index=0, pending=False, in_flight=False)
    d.step(CRASH, "crashed")
    d.step(fault("open"))
    d.step(transport("start"), None, phase="failed")
    d.step(transport("next"), "discarded", pending=False, in_flight=False)


def _main_playback(snapshot):
    return {name: snapshot[name] for name in
            ("index", "current_source", "main_frames", "main_polls", "plays", "source")}


def test_audition(sut):
    d = control_driver(sut)
    d.play()
    before, now = _main_playback(d.snapshot), d.snapshot["now"]
    d.step(transport("audition_again"), "rejected", audition="idle")
    d.step(fault("media_files"))
    d.step(transport("audition"), "rejected", audition="idle", phase="playing", intent="playing")
    d.step(fault("media_files", False))
    for action in ("audition", "audition_again"):
        d.step(transport(action), audition="auditioning", **before)
        d.step(pull(), phase="playing", audition_frames=64, **before)
        for event in ("transition", "transition_ended"):
            d.step(engine_event(event), **before)
        for refused in ("pause", "play", "toggle", "next"):
            d.step(transport(refused), "rejected", audition="auditioning", **before)
        d.step(pull(32), audition_frames=96, **before)
    d.step(transport("resume_autodj"), audition="idle", audition_frames=None, now=now, **before)
    d.step(pull(), phase="playing", main_frames=before["main_frames"] + 64, now=now,
           plays=before["plays"], index=before["index"])
    # An audition can also come before any playback.
    d.step(CRASH, "crashed", phase="idle")
    before = {**_main_playback(d.snapshot), "main_frames": 0, "main_polls": 0}
    d.step(transport("audition"), audition="auditioning", **before)
    d.step(pull(), phase="playing", **before)


def test_return_from_audition(sut):
    d = control_driver(sut)
    d.step(transport("resume_autodj"), "rejected", phase="idle")
    d.play()
    d.step(transport("audition"))
    d.step(pull())
    d.step(transport("resume_autodj"), intent="playing", audition="idle")
    d.step(pull(), phase="playing", silent=False)
    d.step(transport("pause"), phase="paused")
    d.step(pull(), phase="paused")
    d.step(transport("audition"), audition="auditioning")
    d.step(pull())
    frames = d.snapshot["main_frames"]
    d.step(transport("resume_autodj"), intent="playing", audition="idle")
    d.step(pull(), phase="playing", silent=False, main_frames=frames + 64)


def test_source_switch(sut):
    d = control_driver(sut)
    d.play()
    first = d.snapshot["source"]
    item = d.snapshot["now"]
    # The item that plays stays; the one prepared for the old source never starts.
    d.step(switch_source(7), source=7, current_source=first, index=0, now=item)
    d.step(pull(), current_source=first, index=0, now=item)
    d.step(transport("next"), "sent")
    d.step(pull(), current_source=7, index=1)
    before = _main_playback(d.snapshot)
    d.step(fault("persistence"))
    d.step(switch_source(8), "rejected", **before)
    d.step(transport("next"), "sent")
    d.step(pull(), current_source=7, source=7, index=2)
    # What was published had been saved.
    d.step(CRASH, "crashed", source=7)
    d.step(switch_source(9), source=9)
    d.step(CRASH, "crashed", source=9)
    d.play()
    d.step(OBSERVE, "snapshot", source=9, current_source=9)


def test_interruption_resume(sut):
    d = control_driver(sut)
    d.play()
    interrupted = {"phase": "paused", "resume_owed": True, "pause_reason": "interruption"}
    d.step(focus("interruption_began"), **interrupted)
    d.step(pull(), silent=True, **interrupted)
    d.step(focus("observation_delayed"), **interrupted)
    index = d.snapshot["index"]
    d.step(transport("next", "notification"), "sent", index=index + 1, **interrupted)
    d.step(SLEEP, output="suspended_paused")
    d.step(advance(600000), None, **interrupted)
    d.step(focus("interruption_ended"), intent="playing", resume_owed=False)
    d.step(pull(), phase="playing")
    cancelled = {"phase": "paused", "intent": "user_paused", "resume_owed": False}
    for cancel in (transport("pause", "session"), focus("observation_lost"),
                   focus("observation_failed"), focus("focus_lost_permanently")):
        d.step(focus("interruption_began"), resume_owed=True)
        d.step(cancel, **cancelled)
        d.step(focus("interruption_ended"), **cancelled)
        d.step(transport("play"), intent="playing")
        d.step(pull(), phase="playing")
    d.step(focus("interruption_began"), resume_owed=True)
    d.step(transport("play"), intent="playing", resume_owed=False)
    d.step(pull(), phase="playing")
    # A pause by the user or a removed device is no interruption.
    for stop in (transport("pause"), focus("output_became_noisy")):
        d.step(stop, **cancelled)
        d.step(focus("interruption_began"), **cancelled)
        d.step(focus("interruption_ended"), **cancelled)
        d.step(transport("play"), intent="playing")
        d.step(pull(), phase="playing")


def test_output_recovery(sut):
    d = control_driver(sut)
    d.step(fault("open"))
    d.step(transport("start"), None, phase="failed")
    d.step(CRASH, "crashed")
    d.play()
    for error in (*HARMLESS_ERRORS, "other"):
        d.step(audio_error(error), phase="playing", output="running")
        d.step(pull(), phase="playing", output="running")
    index = d.snapshot["index"]
    d.step(fault("open"))
    d.step(advance(4000), None, phase="disconnected", output="lost", intent="playing")
    for _ in range(3):
        d.step(advance(2000), None, phase="disconnected", output="lost")
    d.step(pull(), "rejected", phase="disconnected")
    d.step(fault("open", False))
    d.step(advance(2000), None, intent="playing")
    d.step(pull(), phase="playing", output="running", index=index)


def test_stream_sleep(sut):
    d = control_driver(sut)
    d.step(SLEEP, "rejected")
    d.play()
    d.step(SLEEP, "rejected", output="running")
    for origin in ("app", "session", "notification"):
        d.step(transport("pause", origin), phase="paused")
        d.step(SLEEP, "rejected", output="running")
        d.step(pull(), phase="paused", silent=True)
        d.step(SLEEP, output="suspended_paused", phase="paused")
        d.step(pull(), "rejected", output="suspended_paused")
        d.step(advance(600000), None, output="suspended_paused", phase="paused")
        d.step(transport("play", origin), output="running", intent="playing")
        d.step(pull(), phase="playing", silent=False)
    # The silence of an earlier pause does not count for the next one.
    d.step(transport("pause"))
    d.step(pull(), silent=True)
    d.step(transport("play"))
    d.step(transport("pause"))
    d.step(SLEEP, "rejected", output="running")


def test_lock_miss(sut):
    d = control_driver(sut)
    d.play()
    before = _main_playback(d.snapshot)
    d.step(transport("next"), "sent")
    d.step(fault("render_lock_miss"))
    for count in (1, 2):
        d.step(pull(48), silent=True, in_flight=True, render_lock_misses=count,
               render_lock_missed_frames=48 * count, **before)
    d.step(fault("render_lock_miss", False))
    d.step(pull(), silent=False, render_lock_misses=2, index=1, phase="playing")


def test_lock_miss_after_reopen(sut):
    # A pull that cannot take the lock is not a recovery confirmation.
    d = control_driver(sut)
    held = ("phase", "output", "intent", "supply", "index", "main_frames", "plays")
    d.play()
    d.step(fault("open"))
    d.step(advance(4000), None, phase="disconnected", output="lost")
    d.step(fault("open", False))
    d.step(advance(4000))
    before = {name: d.snapshot[name] for name in held}
    d.step(fault("render_lock_miss"))
    d.step(pull(), silent=True, **before)
    d.step(fault("render_lock_miss", False))
    d.step(pull(), phase="playing", output="running")
    d.step(CRASH, "crashed")
    d.play()
    d.step(audio_error("other"))
    d.step(advance(4000), None, output="reopening")
    before = {name: d.snapshot[name] for name in held}
    d.step(fault("render_lock_miss"))
    d.step(pull(), silent=True, **before)
    d.step(fault("render_lock_miss", False))
    d.step(pull(), phase="playing", output="running")


def test_progress_save_retry(sut):
    d = control_driver(sut)
    d.step(fault("persistence"))
    d.step(transport("start"), phase="starting")
    d.step(pull(), plays=1, save_failed=True, silent=False)
    d.step(fault("persistence", False))
    d.step(advance(60000), None, save_failed=False)
    d.step(CRASH, "crashed", plays=1)


def test_event_overflow_is_reported(sut):
    d = control_driver(sut)
    d.play()
    d.step(fault("overflow"))
    d.step(transport("next"), "sent")
    d.step(pull(), index=1, phase="playing")
    if d.dropped != 1:
        raise ConformanceFailure(f"one event was lost, but dropped is {d.dropped}")
    d.step(fault("overflow", False))
    d.step(pull(), index=1)
    d.step(engine_event("transition"))
    d.step(engine_event("transition_ended"), index=2)
    if d.dropped != 1:
        raise ConformanceFailure("dropped changed without a loss")


def test_interruption_stops_audition(sut):
    d = control_driver(sut)
    for event in ("interruption_began", "output_became_noisy", "focus_lost_permanently"):
        d.play()
        d.step(transport("audition"), audition="auditioning")
        d.step(pull(), phase="playing")
        stopped = {"audition": "idle", "phase": "paused", "resume_owed": False}
        _expect_state(f"{event} during an audition", d.step(focus(event)), **stopped)
        _expect_state(f"after {event}", d.step(focus("interruption_ended")), **stopped)
        d.step(pull(), phase="paused", silent=True)
        d.step(CRASH, "crashed")


def test_removed_output_cancels_resume(sut):
    d = control_driver(sut)
    d.play()
    d.step(focus("interruption_began"), resume_owed=True)
    d.step(pull(), phase="paused")
    _expect_state("output removed during a call", d.step(focus("output_became_noisy")),
                  resume_owed=False, phase="paused")
    _expect_state("after the call", d.step(focus("interruption_ended")),
                  resume_owed=False, phase="paused")


def _dormant(d):
    d.play()
    d.step(transport("pause"), phase="paused")
    d.step(pull(), silent=True)
    d.step(SLEEP, output="suspended_paused")


def test_dormant_error_recovers(sut):
    d = control_driver(sut)
    for error in ("stream_invalidated", "other"):
        d.play()
        d.step(transport("pause"))
        d.step(pull())
        d.step(audio_error(error))
        d.step(fault("open"))
        _expect_state(f"{error} still pending at sleep", d.step(SLEEP, None),
                      output="lost", phase="disconnected")
        d.step(CRASH, "crashed")
        # No time passes: only a player that the error itself wakes has tried to reopen.
        _dormant(d)
        d.step(fault("open"))
        d.step(audio_error(error), None)
        _expect_state(f"{error} while dormant, and reopening fails", d.step(advance(0), None),
                      output="lost", phase="disconnected")
        d.step(CRASH, "crashed")
        # Reopening works, so the output is never shown as lost.
        _dormant(d)
        d.step(audio_error(error), None)
        for ms in (0, 60000, 2000):
            _expect_state(f"{error} while dormant, {ms} ms later", d.step(advance(ms), None),
                          phase="paused")
        d.step(CRASH, "crashed")


def test_event_overflow_keeps_state(sut):
    d = control_driver(sut)
    d.play()
    d.step(transport("next"), "sent")
    second = d.step(pull(), index=1)["now"]
    d.step(transport("stop"), phase="idle")
    d.step(transport("start"), index=0)
    first = d.step(pull(), phase="playing")["now"]
    if first == second:
        raise ConformanceFailure("two items share one id")
    d.step(fault("overflow"))
    d.step(transport("next"), "sent")
    d.step(pull(), index=1)
    d.step(fault("overflow", False))
    _expect_state("the displayed item after a lost event", d.step(pull(), index=1), now=second)


def _library(driver, action, outcome="accepted", **expected):
    view = driver.step(library(action), outcome).get("library", {})
    actual = {key: view.get(key) for key in expected}
    if actual != expected:
        raise ConformanceFailure(f"{action} gave {actual}, expected {expected}")


def test_library_scan(sut):
    d = control_driver(sut)
    d.step(fault("media_files"))
    _library(d, "scan_begin", "rejected", scanId=1, baseline=False, added_order=0)
    d.step(fault("media_files", False))
    _library(d, "scan_partial", "rejected", scanId=2, baseline=False)
    _library(d, "scan_begin", scanId=3, baseline=True, first_seen=False, added_order=1)
    _library(d, "scan_partial", "rejected", first_seen=False, added_order=1)
    _library(d, "scan_empty", scanId=5, baseline=True, added_order=0)
    _library(d, "scan_begin", scanId=6, first_seen=True, added_order=1)


def test_library_edits(sut):
    d = control_driver(sut)
    for number, (edit, revision, labels, bars) in enumerate((
        ("label", [1, 0], [1, 0], 0), ("folder_label", [2, 2], [2, 2], 0),
        ("bars", [3, 2], [2, 2], 32), ("undo_label", [4, 4], [1, 0], 32),
    ), 1):
        _library(d, "scan_begin", scanId=number)
        _library(d, edit, revision=revision, labels=labels, bars=bars)
        _library(d, "scan_publish", revision=revision, labels=labels, bars=bars)
    _library(d, "undo_label", "rejected", revision=[4, 4])


def test_library_analysis(sut):
    d = control_driver(sut)
    _library(d, "scan_begin")
    _library(d, "analysis_claim", busy=1, attempts=1)
    _library(d, "analysis_fail", busy=0, failed=True, analyzed=False)
    _library(d, "analysis_claim", "rejected", attempts=1, busy=0)
    _library(d, "scan_begin")
    _library(d, "analysis_claim", attempts=2)
    _library(d, "analysis_done", analyzed=True, failed=False, busy=0)
    _library(d, "bars")
    _library(d, "label")
    _library(d, "reset_analysis", marker=True, analyzed=True)
    _library(d, "startup", marker=False, bars=32, labels=[1, 0], analyzed=False)
    _library(d, "scan_begin")
    _library(d, "analysis_claim", "rejected", attempts=2)
    _library(d, "scan_begin")
    d.play()
    _library(d, "analysis_claim", busy=1, attempts=3)
    d.step(transport("next"), "waiting", pending=True, in_flight=False)
    _library(d, "analysis_done", busy=0)
    d.step(pull())
    d.step(pull(), index=1, pending=False, in_flight=False)


CASES = (
    Case("control.library_scan", "FP-ORCH-013", test_library_scan),
    Case("control.library_edits", "FP-ORCH-014", test_library_edits),
    Case("control.library_analysis", "FP-ORCH-015", test_library_analysis),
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
    Case("control.progress_retry", "FP-DATA-002", test_progress_save_retry),
    Case("control.phase", "FP-ORCH-001", test_phase),
    Case("control.transport", "FP-ORCH-004", test_transport),
    Case("control.next", "FP-ORCH-005", test_manual_next),
    Case("control.next_paused", "FP-ORCH-005", test_manual_next_while_paused),
    Case("control.next_without_output", "FP-ORCH-005", test_manual_next_without_output),
    Case("control.audition", "FP-ORCH-006", test_audition),
    Case("control.resume_autodj", "FP-ORCH-007", test_return_from_audition),
    Case("control.source_switch", "FP-ORCH-008", test_source_switch),
    Case("control.interruption", "FP-ORCH-010", test_interruption_resume),
    Case("control.output_recovery", "FP-ORCH-012", test_output_recovery),
    Case("control.stream_sleep", "FP-AUD-004", test_stream_sleep),
    Case("control.lock_miss", "FP-AUD-003", test_lock_miss),
    Case("control.lock_miss_reopen", "FP-AUD-003", test_lock_miss_after_reopen),
    Case("control.overflow", "FP-AUD-004", test_event_overflow_is_reported),
    Case("control.audition_interruption", "FP-ORCH-011", test_interruption_stops_audition),
    Case("control.noisy_interruption", "FP-ORCH-010", test_removed_output_cancels_resume),
    Case("control.dormant_error", "FP-ORCH-012", test_dormant_error_recovers),
    Case("control.overflow_state", "FP-ORCH-003", test_event_overflow_keeps_state),
)


def _history(driver, action="observe", outcome=None, **fields):
    if outcome is None:
        outcome = "snapshot" if action == "observe" else "accepted"
    view = driver.step(history(action, **fields), outcome).get("history")
    if not view:
        raise ConformanceFailure("history observation missing")
    return view


def _heard(view):
    return [row["hash"] for row in view["log"]]


def test_history_heard(sut):
    d = control_driver(sut)
    first = d.play()["now"]
    view = _history(d)
    if (_heard(view) != [first] or [row["hash"] for row in view["tracks"]] != [first]
            or view["revision"] < 1):
        raise ConformanceFailure(f"start did not record heard: {view}")
    d.step(engine_event("transition"))
    second = d.step(engine_event("transition_ended"))["now"]
    after = _history(d)
    if first == second or _heard(after) != [second, first]:
        raise ConformanceFailure(f"transition did not record heard: {after}")
    d.step(engine_event("transition_ended"), "rejected")
    if _history(d)["log_total"] != 2:
        raise ConformanceFailure("a duplicate end recorded another play")
    before = _history(d)["log_total"]
    d.step(transport("audition"))
    d.step(pull(32))
    if _history(d)["log_total"] != before:
        raise ConformanceFailure("an audition recorded a play")


def test_history_saturation(sut):
    d = control_driver(sut)
    d.play()
    current = d.snapshot["now"]
    _history(d, "saturate", hash=current)
    d.step(advance(1))
    d.step(transport("stop"))
    d.play()
    track = next(row for row in _history(d)["tracks"] if row["hash"] == current)
    if track["count"] != 4294967295:
        raise ConformanceFailure(f"count overflowed: {track}")


def test_history_remove_duplicate(sut):
    d = control_driver(sut)
    _history(d, "seed_log", bytes='{"at_ms":7,"hash":"a"}\n{"at_ms":7,"hash":"b"}\n')
    before = _history(d)
    reply = d.send(history("remove", at_ms=7))
    if reply["outcome"] == "accepted":
        raise ConformanceFailure("duplicate at_ms was removed")
    after = _history(d)
    if after["log_total"] != before["log_total"]:
        raise ConformanceFailure("duplicate removal changed the log")


def test_history_clear_arrivals(sut):
    d = control_driver(sut)
    current = d.play()["now"]
    played = _history(d)
    cleared = _history(d, "clear_log")
    if cleared["log_total"] != 0 or cleared["tracks"] != played["tracks"]:
        raise ConformanceFailure(f"clearing the log left entries or changed the counts: {cleared}")
    d.step(transport("stop"))
    d.play()
    _history(d, "mark_arrival", hash=current)
    _history(d, "clear_counts")
    view = _history(d)
    if view["tracks"] or view["arrivals"]:
        raise ConformanceFailure(f"cleared counts resurrected arrivals: {view}")
    if view["log_total"] < 1:
        raise ConformanceFailure("clearing counts also cleared the log")


def test_history_truncated_append(sut):
    d = control_driver(sut)
    _history(d, "seed_log", bytes='{"at_ms":1,"hash":"a"}\n{"at_ms":2,"ha')
    played = d.play()["now"]
    view = _history(d)
    if _heard(view) != [played, "a"] or view["log_total"] != 2 or view["partial"]:
        raise ConformanceFailure(f"append after a truncated tail failed: {view}")


def test_history_compact_unreadable(sut):
    d = control_driver(sut)
    _history(d, "seed_log", bytes='broken\n{"at_ms":1,"hash":"keep"}\n')
    _history(d, "compact")
    kept = _history(d)
    raw = kept.get("originals", {}).get("log")
    raw_text = bytes(raw).decode("utf-8", "replace") if isinstance(raw, list) else str(raw or "")
    if kept["log_total"] != 1 or kept["log"][0]["hash"] != "keep" or "broken" not in raw_text:
        raise ConformanceFailure(f"compact dropped an unreadable line: {kept}")
    _history(d, "fault", port="log_read", enabled=True)
    reply = d.send(history("compact"))
    _history(d, "fault", port="log_read", enabled=False)
    view = _history(d)
    if reply["outcome"] == "accepted" or view["log_total"] != 1 or view["log"][0]["hash"] != "keep":
        raise ConformanceFailure(f"compact after a read failure changed the log: {view}")


def test_history_partial_save(sut):
    d = control_driver(sut)
    _history(d, "fault", port="history_save", enabled=True)
    before = _history(d)["revision"]
    phase = d.play()["phase"]
    view = _history(d)
    if phase != "playing" or view["log_total"] < 1 or view["revision"] <= before:
        raise ConformanceFailure(f"partial save hid the successful log: {view}")
    if not view.get("counts_error"):
        raise ConformanceFailure("partial save did not report the failed counts")


def _require_kept(before, after, change):
    if any(after[name] != before[name] for name in ("originals", "revision", "log", "tracks")):
        raise ConformanceFailure(f"{change} changed the history of another process: {after}")


def test_history_contend(sut):
    d = control_driver(sut)
    _history(d, "seed_log", bytes='{"at_ms":1,"hash":"orig"}\n')
    _history(d, "seed_history", bytes='{"orig":{"count":1,"last_played_ms":1}}')
    before = _history(d)
    reply = d.send(history("contend"))
    after = _history(d)
    if reply["outcome"] == "accepted" or after["log"] != before["log"] or after["tracks"] != before["tracks"]:
        raise ConformanceFailure(f"contention changed the originals: {after}")
    _history(d, "fault", port="lock", enabled=True)
    changes = (history("clear_log"), history("clear_counts"), history("clear_track", hash="orig"),
               history("remove", at_ms=1), history("compact"))
    for change in changes:
        reply = d.send(change)
        if reply["outcome"] == "accepted" or reply["error"] != "busy":
            raise ConformanceFailure(f"{change} was not refused as busy: {reply['error']}")
        _require_kept(before, reply["snapshot"]["history"], change)
    d.play()
    view = _history(d)
    _require_kept(before, view, "a play")
    if view["log_error"] != "busy" or view["counts_error"] != "busy":
        raise ConformanceFailure(f"a refused play was not reported: {view}")
    # The lock was the only reason: the same changes work once it is free.
    _history(d, "fault", port="lock", enabled=False)
    for change in changes[2:] + changes[:2]:
        d.step(change)


CASES = CASES + (
    Case("history.heard", "FP-ORCH-016", test_history_heard, capability="history"),
    Case("history.saturation", "FP-DATA-016", test_history_saturation, capability="history"),
    Case("history.remove_duplicate", "FP-DATA-017", test_history_remove_duplicate, capability="history"),
    Case("history.clear_arrivals", "FP-DATA-017", test_history_clear_arrivals, capability="history"),
    Case("history.truncated_append", "FP-DATA-018", test_history_truncated_append, capability="history"),
    Case("history.compact_unreadable", "FP-DATA-018", test_history_compact_unreadable, capability="history"),
    Case("history.partial_save", "FP-DATA-019", test_history_partial_save, capability="history"),
    Case("history.contend", "FP-DATA-019", test_history_contend, capability="history"),
)

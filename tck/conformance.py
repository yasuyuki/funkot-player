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
    focus, history, labeling_mode, library, pull, switch_source, transport,
)
from json_schema import Schema, ValidationError
from sut import SPEC_EDITION, WIRE, WIRE_VERSION, ConformanceFailure
from feedback import ALLOWLIST, EXPORT, FLAGS, LABELS, LIBRARY, META, FeedbackDriver, fault as feedback_fault, install
from tags import (
    BACKUP, LIMIT, OPEN, STORE, TagsDriver, clock, patch, publish, replace, track, write,
)
from tags import fault as tags_fault
from import_ops import (
    CRASH as IMPORT_CRASH, TAKE, ImportDriver, fault as import_fault, finish_part,
    in_flight, seed, stage, stage_legacy, stage_part,
)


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


def _feedback_driver(sut):
    if "feedback" not in _handshake(sut)["capabilities"]:
        raise ConformanceFailure("missing feedback capability")
    return FeedbackDriver(sut)


def _expect_archive(reply, library, flags):
    if reply["error"] is not None:
        raise ConformanceFailure(f"export refused: {reply['error']}")
    if not reply["dest_exists"]:
        raise DefectObserved("export left no archive")
    if tuple(reply["entries"]) != ALLOWLIST:
        raise DefectObserved(f"archive entries {reply['entries']}, expected {list(ALLOWLIST)}")
    if LABELS in reply["archive"] or LABELS in reply["entries"]:
        raise DefectObserved("labels.json is in the archive")
    if reply["archive"].get(LIBRARY) != library or reply["archive"].get(FLAGS) != flags:
        raise DefectObserved(f"archive contents {reply['archive']}")
    if META not in reply["archive"]:
        raise DefectObserved("meta.json is missing")


def test_feedback_allowlist(sut):
    d = _feedback_driver(sut)
    library = '{"aaa":{"intro_bars":16,"funkot":true}}'
    flags = '{"aaa\\tbbb":{"count":1,"last_flagged_ms":2}}'
    labels = '{"aaa":{"verdict":true,"labeled_at_ms":1}}'
    d.send(install(**{LIBRARY: library, FLAGS: flags, LABELS: labels}))
    _expect_archive(d.export(), library, flags)
    if d.reply["files"] != {LIBRARY: library, FLAGS: flags, LABELS: labels}:
        raise DefectObserved("export changed a source file")


def test_feedback_missing_defaults(sut):
    d = _feedback_driver(sut)
    d.send(install())
    _expect_archive(d.export(), "{}", "{}")
    d.send(install(**{LIBRARY: '{"aaa":{"intro_bars":8}}'}))
    _expect_archive(d.export(), '{"aaa":{"intro_bars":8}}', "{}")


def test_feedback_corrupt_sources(sut):
    d = _feedback_driver(sut)
    good = {
        LIBRARY: '{"aaa":{"intro_bars":16}}',
        FLAGS: '{"aaa\\tbbb":{"count":1,"last_flagged_ms":2}}',
        LABELS: '{"aaa":{"verdict":false,"labeled_at_ms":1}}',
    }
    for name in (LIBRARY, FLAGS, LABELS):
        files = {**good, name: "{"}
        d.send(install(**files))
        reply = d.export()
        if reply["error"] in (None, "") or reply["dest_exists"] or reply["entries"]:
            raise DefectObserved(f"damaged {name} was exported: {reply}")
        if reply["files"] != files:
            raise DefectObserved(f"damaged {name} was rewritten")


def test_feedback_unknown_flags(sut):
    d = _feedback_driver(sut)
    flags = '{"aaa\\tbbb":{"count":1,"last_flagged_ms":2,"extra":true}}'
    d.send(install(**{FLAGS: flags}))
    reply = d.export()
    if reply["error"] in (None, "") or reply["dest_exists"]:
        raise DefectObserved(f"unknown flags.json key was exported: {reply}")
    if reply["files"].get(FLAGS) != flags:
        raise DefectObserved("unknown flags.json key was rewritten")


def test_feedback_write_failure(sut):
    d = _feedback_driver(sut)
    d.send(install(**{LIBRARY: "{}", FLAGS: "{}"}))
    d.send(feedback_fault("write"))
    reply = d.export()
    if reply["error"] in (None, "") or reply["dest_exists"]:
        raise DefectObserved(f"a failed write left the archive: {reply}")
    d.send(feedback_fault(None))
    _expect_archive(d.export(), "{}", "{}")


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
    d.step(pull(), silent=True)
    d.step(transport("audition"), audition="auditioning")
    d.step(SLEEP, "rejected", output="running")
    d.step(transport("resume_autodj"), audition="idle")
    d.step(transport("pause"), phase="paused")
    d.step(pull(), silent=True)
    d.step(fault("audition_prepare"))
    d.step(transport("audition"), audition="idle")
    d.step(SLEEP, "rejected", output="running")
    d.step(fault("audition_prepare", False), audition="auditioning")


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


def test_resume_failed_recovers(sut):
    d = control_driver(sut)
    d.play()
    d.step(transport("pause"), phase="paused")
    d.step(pull(), silent=True)
    d.step(SLEEP, output="suspended_paused")
    d.step(fault("resume_failed"))
    d.step(transport("play"), intent="playing")
    d.step(pull(), phase="playing", output="running", silent=False)
    d.step(fault("resume_failed", False))
    d.step(transport("pause"), phase="paused")
    d.step(pull(), silent=True)
    d.step(SLEEP, output="suspended_paused")
    d.step(fault("resume_failed"))
    d.step(fault("open"))
    d.step(transport("play"), None, output="lost", phase="disconnected")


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


def tags_driver(sut):
    if "tags" not in _handshake(sut)["capabilities"]:
        raise CapabilityNotDeclared("the SUT does not declare tags")
    return TagsDriver(sut)


def import_driver(sut):
    if "import" not in _handshake(sut)["capabilities"]:
        raise CapabilityNotDeclared("the SUT does not declare import")
    return ImportDriver(sut)


def test_import_same_name(sut):
    d = import_driver(sut)
    d.send(stage("a", "01.mp3", "same"))
    d.send(stage("b", "01.mp3", "same"))
    reply = d.send(TAKE)
    music = reply["music"]
    if list(music.values()) != ["same", "same"] or "01.mp3" not in music or "01 (2).mp3" not in music:
        raise ConformanceFailure(f"same-name shares were not both kept: {music}")
    if reply["result"]["tracks"] != 2:
        raise ConformanceFailure(f"same-name shares counted {reply['result']}")


def test_import_no_overwrite(sut):
    d = import_driver(sut)
    d.send(seed("01.mp3", "original"))
    d.send(stage("a", "01.mp3", "shared"))
    reply = d.send(TAKE)
    if reply["music"].get("01.mp3") != "original" or reply["music"].get("01 (2).mp3") != "shared":
        raise ConformanceFailure(f"an existing track was replaced: {reply['music']}")


def test_import_unsupported(sut):
    d = import_driver(sut)
    d.send(stage("a", "photo.jpg", "photo"))
    reply = d.send(TAKE)
    if reply["music"] or reply["result"]["skipped"] != 1 or reply["result"]["tracks"]:
        raise ConformanceFailure(f"an unsupported file was not skipped: {reply}")


def test_import_sanitize(sut):
    d = import_driver(sut)
    d.send(stage("a", ".hidden.mp3", "hidden"))
    d.send(stage("b", "..dots.mp3", "dots"))
    reply = d.send(TAKE)
    if reply["music"].get("hidden.mp3") != "hidden" or reply["music"].get("dots.mp3") != "dots":
        raise ConformanceFailure(f"a hostile name was kept: {reply['music']}")
    if any(name.startswith(".") for name in reply["music"]):
        raise ConformanceFailure(f"a leading dot remained: {reply['music']}")


def test_import_part_in_flight(sut):
    d = import_driver(sut)
    d.send(in_flight(True))
    d.send(stage_part("a", "01.mp3", "half"))
    reply = d.send(TAKE)
    if "a.part/01.mp3" not in reply["staging"] or reply["music"]:
        raise ConformanceFailure(f"a live .part was collected: {reply}")
    if not reply["result"]["in_flight"]:
        raise ConformanceFailure("a live copy was not reported as in_flight")


def test_import_part_idle(sut):
    d = import_driver(sut)
    d.send(stage_part("a", "01.mp3", "half"))
    reply = d.send(TAKE)
    if reply["staging"] or reply["music"] or reply["result"]["tracks"]:
        raise ConformanceFailure(f"an idle .part was kept: {reply}")


def test_import_legacy(sut):
    d = import_driver(sut)
    d.send(stage_legacy("01.mp3", "legacy"))
    reply = d.send(TAKE)
    if reply["music"].get("01.mp3") != "legacy" or reply["staging"]:
        raise ConformanceFailure(f"a flat staging file was not imported: {reply}")


def test_import_read_dir_fail(sut):
    d = import_driver(sut)
    d.send(seed("keep.wav", "keep"))
    d.send(stage("a", "01.mp3", "shared"))
    d.send(import_fault("read_dir"))
    reply = d.send(TAKE)
    if reply["music"].get("keep.wav") != "keep" or "01.mp3" in reply["music"]:
        raise ConformanceFailure(f"a failed listing changed music: {reply['music']}")
    if "a/01.mp3" not in reply["staging"]:
        raise ConformanceFailure(f"a failed listing dropped the staged original: {reply['staging']}")
    d.send(import_fault(None))
    d.send(IMPORT_CRASH)
    kept = d.send(TAKE)
    if kept["music"].get("keep.wav") != "keep" or kept["music"].get("01.mp3") != "shared":
        raise ConformanceFailure(f"the original was not recoverable after a crash: {kept}")


def _shown(driver, path):
    """What the track shows: its year, and each tag name with its origin."""
    effective = driver.tracks[path]["effective"]
    years = [(t["value"], t["origin"]) for t in effective if t["kind"] == "year"]
    names = {t["value"]: t["origin"] for t in effective if t["kind"] == "tag"}
    if len(years) > 1 or len(years) + len(names) != len(effective):
        raise ConformanceFailure(f"{path} shows two years or one tag twice: {effective}")
    return (years[0] if years else None), names


def _expect_tags(driver, path, year, **names):
    shown = _shown(driver, path)
    if shown != (year, names):
        raise DefectObserved(f"after {driver.commands[-1]}, {path} shows {shown}, "
                             f"expected {(year, names)}")


def test_tag_identity(sut):
    d = tags_driver(sut)
    d.send(publish(track("a.mp3", "h1", ["Funkot", "FUNKOT", " R&B/Soul "])))
    if len(_shown(d, "a.mp3")[1]) != 2:
        raise DefectObserved(f"embedded names that are one tag show twice: {_shown(d, 'a.mp3')}")
    d.send(publish(track("a.mp3", "h1", ["Funkot"])))
    d.edit(["a.mp3"], patch(add=["  funkot\t"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", None, funkot="both")
    # A decomposed é is saved composed. Case folding is for ASCII only.
    d.edit(["a.mp3"], patch(add=["Cafe\u0301"], remove=["FUNKOT"]), counts=(1, 0))
    d.edit(["a.mp3"], patch(add=["Caf\u00e9"]), counts=(0, 1))
    d.edit(["a.mp3"], patch(add=["CAF\u00c9"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", None, **{"Caf\u00e9": "manual", "CAF\u00c9": "manual"})
    d.edit(["a.mp3"], patch(remove=["Caf\u00e9", "CAF\u00c9"]))
    for name in ("", " \u3000", "a\nb", "a\u0085b", "a" * 129, "\U0001f3b5" * 129):
        d.edit(["a.mp3"], patch(add=["Kota", name]), "invalid_input")
        d.edit(["a.mp3"], patch(remove=[name]), "invalid_input")
    longest = ("a" * 128, "\U0001f3b5" * 128, "e\u0301" * 128)
    d.edit(["a.mp3"], patch(add=longest), counts=(1, 0))
    _expect_tags(d, "a.mp3", None,
                 **{longest[0]: "manual", longest[1]: "manual", "\u00e9" * 128: "manual"})
    d.edit(["a.mp3"], patch(remove=longest))
    # A name made of digits is not a year.
    d.edit(["a.mp3"], patch(2023, add=["2024"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", ("2023", "manual"), **{"2024": "manual"})
    d.edit(["a.mp3"], patch(remove=["2023"]))
    d.edit(["a.mp3"], patch("unset"))
    _expect_tags(d, "a.mp3", None, **{"2024": "manual"})
    for year in (0, 999, 10000):
        d.edit(["a.mp3"], patch(year), "invalid_input")
    for year in (1000, 9999):
        d.edit(["a.mp3"], patch(year))
        _expect_tags(d, "a.mp3", (str(year), "manual"), **{"2024": "manual"})
    d.send(OPEN)
    d.send(publish(track("a.mp3", "h1", ["Funkot"])))
    _expect_tags(d, "a.mp3", ("9999", "manual"), **{"2024": "manual"})


def test_automatic_year(sut):
    d = tags_driver(sut)

    def expect(status, year, years, metadata="ready"):
        d.send(publish(track("a.mp3", "h1", ["Pop"], years, metadata)))
        view = d.tracks["a.mp3"]
        shown = (_shown(d, "a.mp3")[0] or (None,))[0]
        actual = (view["year_status"], view["auto_year"], shown)
        if actual != (status, year, year and str(year)):
            raise DefectObserved(f"{years} ({metadata}) gave {actual}, expected {status}, {year}")

    best_last = [("original", "1990"), ("release", "2022"), ("generic", "2021-05"),
                 ("recording", "2020-02-29T23:59:59+09:00")]
    expect("resolved", 2020, best_last)
    expect("resolved", 2021, best_last[:3])
    expect("resolved", 2022, best_last[:2])
    expect("missing", None, best_last[:1])
    expect("missing", None, [])
    # A problem of the best kind is reported. The next kind does not hide it.
    for status, value in (("invalid", "2021-02-29"), ("invalid", "0999"), ("invalid", "20"),
                          ("invalid", "2020\n"), ("conflict", "2019\n2020"), ("future", "2027")):
        expect(status, None, [("recording", value), ("release", "2022")])
    expect("conflict", None, [("generic", "2019"), ("generic", "2020")])
    expect("resolved", 2020, [("generic", "2020"), ("generic", "2020-01\n2020")])
    # Values from an older or failed extraction are not used.
    for metadata in ("pending", "error"):
        d.send(publish(track("a.mp3", "h1", ["Pop"], [("recording", "2020")], metadata)))
        if d.tracks["a.mp3"]["metadata_status"] != metadata:
            raise DefectObserved(f"{metadata} metadata shows as {d.tracks['a.mp3']}")
        _expect_tags(d, "a.mp3", None)
    # A new year begins without a scan. An edit based on the old list is then refused.
    expect("future", None, [("recording", "2027")])
    old = d.revision
    d.send(clock(2027))
    _expect_tags(d, "a.mp3", ("2027", "embedded"), Pop="embedded")
    d.edit(["a.mp3"], patch(2000), "stale_revision", revision=old)
    for change, shown in ((2000, ("2000", "manual")), ("unset", None),
                          ("auto", ("2027", "embedded"))):
        d.edit(["a.mp3"], patch(change), counts=(1, 0))
        _expect_tags(d, "a.mp3", shown, Pop="embedded")


def test_effective_tags(sut):
    d = tags_driver(sut)
    index = publish(track("a.mp3", "h1", ["Funkot", "Pop"]))
    d.send(index)
    d.edit(["a.mp3"], patch(add=["FUNKOT", "Kota"], remove=["pop"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", None, FUNKOT="both", Kota="manual")
    # The choices hold after a restart and a scan, also when the file gains or loses tags.
    d.send(OPEN)
    d.send(publish(track("a.mp3", "h1", ["POP", "Breaks"])))
    _expect_tags(d, "a.mp3", None, FUNKOT="manual", Kota="manual", Breaks="embedded")
    d.send(index)
    d.edit(["a.mp3"], patch(add=["Pop"], remove=["funkot"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", None, Pop="both", Kota="manual")
    d.edit(["a.mp3"], patch(add=["x"], remove=["X"]), "invalid_input")
    d.edit(["a.mp3"], patch(add=["Funkot"], remove=["Pop", "Kota"]))
    _expect_tags(d, "a.mp3", None, Funkot="both")
    # Embedded and added tags share one limit.
    many = [f"g{i}" for i in range(LIMIT - 1)]
    d.send(publish(track("b.mp3", "h2", many)))
    d.edit(["b.mp3"], patch(add=["x", "y"]), "invalid_input")
    d.edit(["b.mp3"], patch(add=["x"]), counts=(1, 0))
    d.edit(["b.mp3"], patch(add=["y"]), "invalid_input")
    d.edit(["b.mp3"], patch(add=["y"], remove=["g0"]), counts=(1, 0))
    if len(_shown(d, "b.mp3")[1]) != LIMIT:
        raise DefectObserved(f"{LIMIT} tags show as {_shown(d, 'b.mp3')}")
    d.send(publish(track("b.mp3", "h2", [*many, "more", "most"])))
    _expect_tags(d, "b.mp3", None, x="manual", y="manual")


def test_tag_batch(sut):
    d = tags_driver(sut)
    d.edit(["a.mp3"], patch(add=["x"]), "identity_unavailable")
    d.send(publish(track("a.mp3", "h1"), track("copy.mp3", "h1"), track("b.mp3", "h2"),
                   track("c.mp3", None)))
    d.edit([], patch(add=["x"]), "invalid_input")
    for other, hashes, error in (("none.mp3", {}, "identity_unavailable"),
                                 ("c.mp3", {}, "identity_unavailable"),
                                 ("b.mp3", {"b.mp3": "h1"}, "identity_changed")):
        for paths in (["a.mp3", other], [other, "a.mp3"]):
            d.edit(paths, patch(add=["x"]), error, hashes=hashes)
    for text in ("other content", None):
        d.send(replace("b.mp3", text))
        d.edit(["a.mp3", "b.mp3"], patch(add=["x"]), "identity_changed")
    d.send(replace("b.mp3", "h2"))
    if STORE in d.reply["files"]:
        raise DefectObserved("a refused edit was saved")
    d.edit(["a.mp3", "copy.mp3", "b.mp3"], patch(2020, add=["x"]), counts=(2, 0))
    d.edit(["copy.mp3"], patch(add=["y"]), counts=(1, 0))
    for path in ("a.mp3", "copy.mp3"):
        _expect_tags(d, path, ("2020", "manual"), x="manual", y="manual")
    _expect_tags(d, "b.mp3", ("2020", "manual"), x="manual")
    # The same edit again saves nothing, so the list is still current.
    revision, files = d.revision, d.reply["files"]
    for change in (patch(), patch(2020, add=["x"])):
        d.edit(["a.mp3", "b.mp3"], change, counts=(0, 2))
        if (d.revision, d.reply["files"]) != (revision, files):
            raise DefectObserved("an edit that changes nothing was saved")
    d.edit(["a.mp3", "b.mp3"], patch(add=["y"]), counts=(1, 1))


def test_concurrent_tag_edits(sut):
    d = tags_driver(sut)
    index = publish(track("a.mp3", "h1", ["Pop"]), track("b.mp3", "h2"))
    d.send(index)
    first = d.revision
    d.edit(["a.mp3"], patch(add=["first"]), counts=(1, 0))
    d.edit(["a.mp3"], patch(add=["second"]), "stale_revision", revision=first)
    _expect_tags(d, "a.mp3", None, Pop="embedded", first="manual")
    old = d.revision
    d.send(publish(track("a.mp3", "h1", ["Rock"]), track("b.mp3", "h2")))
    d.edit(["a.mp3"], patch(remove=["Pop"]), "stale_revision", revision=old)
    # Another process saves between the list and the edit. Its edit survives.
    saved = json.loads(d.reply["files"][STORE])
    saved["generation"] += 1
    saved["tracks"]["h2"] = {"manual_additions": ["theirs"]}
    d.send(write(STORE, json.dumps(saved)))
    d.edit(["a.mp3"], patch(add=["second"]), "stale_revision")
    d.edit(["a.mp3"], patch(add=["second"]), counts=(1, 0))
    _expect_tags(d, "a.mp3", None, Rock="embedded", first="manual", second="manual")
    _expect_tags(d, "b.mp3", None, theirs="manual")
    # Another process holds the tags, also after a restart.
    d.send(tags_fault("lock"))
    d.edit(["a.mp3"], patch(add=["third"]), "busy")
    d.send(OPEN)
    d.send(index)
    d.edit(["a.mp3"], patch(add=["third"]), "busy")
    d.send(tags_fault(None))
    d.edit(["a.mp3"], patch(add=["third"]), counts=(1, 0))


def test_tag_save_failure(sut):
    d = tags_driver(sut)
    index = publish(track("a.mp3", "h1", ["Pop"]), track("b.mp3", "h2"))
    d.send(index)
    d.edit(["a.mp3"], patch(2020, add=["old"]))
    revision = d.revision
    for step in ("write", "replace"):
        d.send(tags_fault(step))
        d.edit(["a.mp3", "b.mp3"], patch("unset", add=["new"], remove=["old"]), "persist_failed")
        _expect_tags(d, "a.mp3", ("2020", "manual"), Pop="embedded", old="manual")
        if d.revision != revision:
            raise DefectObserved("a failed save made the list outdated")
    d.send(OPEN)
    d.send(index)
    _expect_tags(d, "a.mp3", ("2020", "manual"), Pop="embedded", old="manual")
    d.send(tags_fault(None))
    d.edit(["a.mp3", "b.mp3"], patch(add=["new"]), counts=(2, 0))


TAGS_V1 = json.dumps({"schema_version": 1, "generation": 4, "tracks": {
    "h1": {"year": {"mode": "set", "value": 2020},
           "manual_additions": [{"kind": "custom", "value": "Practice"},
                                {"kind": "genre", "value": "Kota"}],
           "suppressed_auto_tags": [{"kind": "genre", "value": "Pop"},
                                    {"kind": "genre", "value": "kota"}]}}}, indent=1)


def test_tag_migration(sut):
    d = tags_driver(sut)
    index = publish(track("a.mp3", "h1", ["Pop", "Funkot"]), track("b.mp3", "h2"))

    def start(*files):
        for file in files:
            d.send(file)
        d.send(OPEN)
        if d.reply["files"].get(STORE) != TAGS_V1:
            raise DefectObserved("starting rewrote the schema 1 file")
        d.send(index)

    def expect_files(what, backup, version):
        files = d.reply["files"]
        actual = (files.get(BACKUP), json.loads(files[STORE])["schema_version"])
        if actual != (backup, version):
            raise DefectObserved(f"{what}: copy and schema are {actual}")

    old = ("2020", "manual")
    start(write(STORE, TAGS_V1))
    # Both kinds are names, and an addition wins over an exclusion of the same name.
    _expect_tags(d, "a.mp3", old, Funkot="embedded", Practice="manual", Kota="manual")
    d.edit(["a.mp3"], patch(2020, add=["Kota"]), counts=(0, 1))
    expect_files("an edit without a change", None, 1)
    for step, backup in (("backup", None), ("write", TAGS_V1), ("replace", TAGS_V1)):
        d.send(tags_fault(step))
        d.edit(["b.mp3"], patch(add=["new"]), "persist_failed")
        expect_files(f"after a failed {step}", backup, 1)
    d.send(tags_fault(None))
    # The copy from the failed save is the same, so it serves again.
    d.edit(["b.mp3"], patch(add=["new"]), counts=(1, 0))
    expect_files("after the first save", TAGS_V1, 2)
    d.send(OPEN)
    d.send(index)
    _expect_tags(d, "a.mp3", old, Funkot="embedded", Practice="manual", Kota="manual")
    _expect_tags(d, "b.mp3", None, new="manual")
    # A copy of something else is the only one of its data.
    start(write(STORE, TAGS_V1), write(BACKUP, "another copy"))
    d.edit(["b.mp3"], patch(add=["new"]), "persist_failed")
    expect_files("beside another copy", "another copy", 1)


def test_unreadable_tags(sut):
    d = tags_driver(sut)
    index = publish(track("a.mp3", "h1", ["Pop"], [("recording", "2020")]))

    def expect_read_only(status, text):
        d.edit(["a.mp3"], patch(add=["x"]), "store_read_only")
        if d.reply["snapshot"]["store_status"] != status or d.reply["files"][STORE] != text:
            raise DefectObserved(f"{text} shows as {d.reply['snapshot']['store_status']} "
                                 f"and is now {d.reply['files'][STORE]}")
        _expect_tags(d, "a.mp3", ("2020", "embedded"), Pop="embedded")

    bad_tag = {"schema_version": 2, "tracks": {"h1": {"manual_additions": [" x"]}}}
    bad_year = {"schema_version": 2, "tracks": {"h1": {"year": {"mode": "set", "value": 999}}}}
    bad_kind = {"schema_version": 1, "tracks": {
        "h1": {"manual_additions": [{"kind": "mood", "value": "x"}]}}}
    for status, text in (
        ("corrupt", ""), ("corrupt", '{"schema_version": 2, "tra'), ("corrupt", "{}"),
        *(("corrupt", json.dumps(value)) for value in (bad_tag, bad_year, bad_kind)),
        ("unsupported_schema", '{"schema_version": 3, "tracks": ["later form"]}'),
    ):
        d.send(write(STORE, text))
        d.send(OPEN)
        d.send(index)
        expect_read_only(status, text)
    # The file is readable again, but this process could not read it when it started.
    good = '{"schema_version": 2, "generation": 1}'
    d.send(write(STORE, good))
    d.send(tags_fault("read"))
    d.send(OPEN)
    d.send(index)
    expect_read_only("io_error", good)
    d.send(tags_fault(None))
    d.send(OPEN)
    d.send(index)
    d.edit(["a.mp3"], patch(add=["x"]), counts=(1, 0))
    # The file breaks while the player runs.
    d.send(write(STORE, "{"))
    expect_read_only("corrupt", "{")


def _optional_control(sut, capability):
    """Drive the control op, whose snapshot has a member named as the capability."""
    d = control_driver(sut)
    if capability not in d.send(OBSERVE)["snapshot"]:
        raise ConformanceFailure(f"the snapshot has no {capability}")
    return d


def test_now_playing_projection(sut):
    d = _optional_control(sut, "now_playing")
    schema = Schema.load("now-playing")

    def step(command, title, playing, outcome="accepted"):
        response = d.step(command, outcome)["now_playing"]
        try:
            schema.validate(response)
        except ValidationError as error:
            raise ConformanceFailure(f"{response} is not a response: {error}") from error
        # The tracks of this op have no tags, and their item id is their filename.
        expected = {"version": 1, "title": title, "artist": "", "playing": playing}
        if response != expected:
            raise DefectObserved(f"after {command}: {response}, expected {expected}")

    step(OBSERVE, "", False, "snapshot")
    step(transport("start"), "", False)
    d.step(pull())
    first = d.snapshot["now"]
    step(OBSERVE, first, True, "snapshot")
    step(fault("stall"), first, True)
    step(pull(), first, False)
    step(fault("stall", False), first, False)
    step(pull(), first, True)
    step(transport("pause"), first, False)
    step(transport("play"), first, False)
    step(pull(), first, True)
    # The track changes when the transition ends, not when the next one is first heard.
    step(engine_event("transition"), first, True)
    step(pull(), first, True)
    d.step(engine_event("transition_ended"))
    second = d.snapshot["now"]
    if second == first:
        raise DefectObserved("the track did not change at the end of the transition")
    step(OBSERVE, second, True, "snapshot")
    for before in ((), (transport("pause"),)):
        for command in before:
            d.step(command)
        step(transport("audition"), "", False)
        step(pull(), "", False)
        step(engine_event("transition"), "", False)
        step(engine_event("transition_ended"), "", False)
        d.step(transport("resume_autodj"))
        step(pull(), second, True)
    step(transport("audition"), "", False)
    step(focus("interruption_began"), second, False)
    step(transport("play"), second, False)
    step(pull(), second, True)
    # A lost output is silent, and its track stays current.
    d.step(fault("open"))
    step(advance(4000), second, False)


def _now_playing(sut, **query):
    """Ask one question about the current-track API."""
    _handshake(sut)
    reply = sut.request("now_playing", query=query)
    _expect(reply, "now_playing_ok")
    return reply["result"]


def _expect_answer(sut, expected, **query):
    actual = _now_playing(sut, **query)
    if actual != expected:
        raise DefectObserved(f"{query} gave {actual}, expected {expected}")


def test_now_playing_metadata(sut):
    for title, artist, expected in (
        ("Title", "Artist", ("Title", "Artist")),
        ("  \u66f2 \u540d\t", "\u3000Artist ", ("\u66f2 \u540d", "Artist")),
        (None, "Artist", ("a b.wav", "Artist")), ("", "", ("a b.wav", "")),
        (" \t", "\u3000", ("a b.wav", "")), ("Title", None, ("Title", "")),
        (None, None, ("a b.wav", "")),
    ):
        _expect_answer(sut, dict(zip(("title", "artist"), expected)),
                       kind="metadata", path="music/a b.wav", title=title, artist=artist)


def test_current_track_port(sut):
    for setting, listen in (
        (None, None), ("0", None), ("1", "127.0.0.1:1"), ("43123", "127.0.0.1:43123"),
        ("65535", "127.0.0.1:65535"), ("65536", None), ("-1", None), ("", None), ("http", None),
        ("43123 ", None), ("0.0.0.0:43123", None),
    ):
        _expect_answer(sut, {"listen": listen}, kind="port", setting=setting)


def test_current_track_requests(sut):
    def expect(status, request, port=43123):
        actual = _now_playing(sut, kind="request", port=port, bytes=list(request))
        if actual != {"status": status}:
            shown = request if len(request) < 200 else f"a request of {len(request)} bytes"
            raise DefectObserved(f"{shown} on port {port} gave {actual}, expected {status}")

    def request(*headers, line="GET /now-playing HTTP/1.1"):
        return "".join(f"{text}\r\n" for text in (line, *headers, "")).encode("utf-8")

    host = "Host: 127.0.0.1:43123"
    good = request(host)
    expect(200, good)
    expect(200, request("Accept: */*", "hOST:  LocalHost:43123 ", "X-Note: \u66f2"))
    # An HTTP client leaves the default port out.
    for name in ("127.0.0.1", "localhost", "localhost:80"):
        expect(200, request(f"Host: {name}"), 80)
    # Not an HTTP/1.1 request, or not a complete one.
    for line in ("", "GET", "GET /now-playing", "GET /now-playing HTTP/1.0",
                 "GET /now-playing HTTP/2", "GET /now playing HTTP/1.1"):
        expect(400, request(host, line=line))
    for broken in (b"", b"\r\n\r\n", good[:-2], request("no colon", host),
                   good[:-4] + b"\r\nX: \xff\r\n\r\n"):
        expect(400, broken)
    empty = request(host, "X: ")
    for size, status in ((8191, 200), (8192, 400), (9000, 400)):
        expect(status, request(host, "X: " + "a" * (size - len(empty))))
    # Anything that a browser page or another host may have sent, whatever it asks for.
    for headers in (
        (), ("Host:",), ("Host: 127.0.0.1",), ("Host: 127.0.0.1:1",), ("Host: example.com:43123",),
        ("Host: localhost.example.com:43123",), ("Host: 192.168.0.2:43123",),
        (host, host), (host, "Host: example.com"), ("Host: example.com", host),
        (host, "Origin: http://127.0.0.1:43123"), (host, "origin: null"),
    ):
        for line in ("GET /now-playing HTTP/1.1", "POST /now-playing HTTP/1.1",
                     "GET /other HTTP/1.1", "POST /other HTTP/1.1"):
            expect(403, request(*headers, line=line))
    for method in ("POST", "HEAD", "OPTIONS", "get"):
        for path in ("/now-playing", "/other"):
            expect(405, request(host, line=f"{method} {path} HTTP/1.1"))
    for path in ("/", "/other", "/now-playing/", "/now-playing?x=1", "/Now-Playing"):
        expect(404, request(host, line=f"GET {path} HTTP/1.1"))


NORMAL_START = {"head_only_secs": None, "retain_history": False, "first_track_preparing": True}
LABELING_START = {"head_only_secs": 20, "retain_history": True, "first_track_preparing": False}


def _expect_labeling(d, command, active, following, outcome="accepted"):
    shown = d.step(command, outcome)["labeling"]
    start = {None: None, False: NORMAL_START, True: LABELING_START}[active]
    expected = {"active": active, "next": following, "start": start}
    if shown != expected:
        raise DefectObserved(f"after {command}: {shown}, expected {expected}")


def test_labeling_start(sut):
    d = _optional_control(sut, "labeling")
    _expect_labeling(d, OBSERVE, None, False, "snapshot")
    _expect_labeling(d, transport("start"), False, False)
    _expect_labeling(d, transport("stop"), None, False)
    _expect_labeling(d, labeling_mode(True), None, True)
    _expect_labeling(d, transport("start"), True, True)
    _expect_labeling(d, pull(), True, True)
    _expect_labeling(d, transport("stop"), None, True)
    # An audition before any playback starts the player too.
    _expect_labeling(d, transport("audition"), True, True)


def test_labeling_change(sut):
    d = _optional_control(sut, "labeling")
    d.play()
    _expect_labeling(d, labeling_mode(True), False, True)
    for command in (pull(), transport("pause"), transport("audition"), transport("resume_autodj")):
        _expect_labeling(d, command, False, True)
    # A mode that cannot be saved does not take effect.
    d.step(fault("persistence"))
    _expect_labeling(d, labeling_mode(False), False, True, "rejected")
    d.step(fault("persistence", False))
    _expect_labeling(d, CRASH, None, True, "crashed")
    _expect_labeling(d, transport("start"), True, True)
    _expect_labeling(d, labeling_mode(False), True, False)
    _expect_labeling(d, labeling_mode(True), True, True)
    _expect_labeling(d, labeling_mode(False), True, False)
    _expect_labeling(d, transport("stop"), None, False)
    _expect_labeling(d, transport("start"), False, False)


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
    Case("feedback.allowlist", "FP-DATA-009", test_feedback_allowlist, "feedback"),
    Case("feedback.missing", "FP-DATA-009", test_feedback_missing_defaults, "feedback"),
    Case("feedback.corrupt", "FP-DATA-009", test_feedback_corrupt_sources, "feedback"),
    Case("feedback.unknown_flags", "FP-DATA-020", test_feedback_unknown_flags, "feedback"),
    Case("feedback.write_failure", "FP-DATA-009", test_feedback_write_failure, "feedback"),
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
    Case("control.resume_failed", "FP-ORCH-012", test_resume_failed_recovers),
    Case("control.lock_miss", "FP-AUD-003", test_lock_miss),
    Case("control.lock_miss_reopen", "FP-AUD-003", test_lock_miss_after_reopen),
    Case("control.overflow", "FP-AUD-004", test_event_overflow_is_reported),
    Case("control.audition_interruption", "FP-ORCH-011", test_interruption_stops_audition),
    Case("control.noisy_interruption", "FP-ORCH-010", test_removed_output_cancels_resume),
    Case("control.dormant_error", "FP-ORCH-012", test_dormant_error_recovers),
    Case("control.overflow_state", "FP-ORCH-003", test_event_overflow_keeps_state),
    Case("tags.identity", "FP-DATA-011", test_tag_identity, "tags"),
    Case("tags.automatic_year", "FP-DATA-012", test_automatic_year, "tags"),
    Case("tags.effective", "FP-DATA-013", test_effective_tags, "tags"),
    Case("tags.batch", "FP-DATA-014", test_tag_batch, "tags"),
    Case("tags.concurrent", "FP-DATA-014", test_concurrent_tag_edits, "tags"),
    Case("tags.save_failure", "FP-DATA-014", test_tag_save_failure, "tags"),
    Case("tags.migration", "FP-DATA-015", test_tag_migration, "tags"),
    Case("tags.unreadable", "FP-DATA-015", test_unreadable_tags, "tags"),
    Case("now_playing.projection", "FP-ORCH-017", test_now_playing_projection, "now_playing"),
    Case("now_playing.metadata", "FP-ORCH-017", test_now_playing_metadata, "now_playing"),
    Case("now_playing.port", "FP-PLAT-004", test_current_track_port, "now_playing"),
    Case("now_playing.requests", "FP-PLAT-004", test_current_track_requests, "now_playing"),
    Case("labeling.start", "FP-ORCH-018", test_labeling_start, "labeling"),
    Case("labeling.change", "FP-ORCH-018", test_labeling_change, "labeling"),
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
    Case("import.same_name", "FP-DATA-021", test_import_same_name, capability="import"),
    Case("import.no_overwrite", "FP-DATA-021", test_import_no_overwrite, capability="import"),
    Case("import.unsupported", "FP-DATA-021", test_import_unsupported, capability="import"),
    Case("import.sanitize", "FP-DATA-021", test_import_sanitize, capability="import"),
    Case("import.part_in_flight", "FP-DATA-022", test_import_part_in_flight, capability="import"),
    Case("import.part_idle", "FP-DATA-022", test_import_part_idle, capability="import"),
    Case("import.legacy", "FP-DATA-022", test_import_legacy, capability="import"),
    Case("import.read_dir_fail", "FP-DATA-022", test_import_read_dir_fail, capability="import"),
)

"""Check control traces of any implementation against the TLA+ models (trace validation).

A trace is accepted when its model has a behaviour with the same commands, outcomes and
snapshots, and no rule of the model breaks on the way.
"""

import argparse
import json
import re
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from os import cpu_count
from pathlib import Path

sys.dont_write_bytecode = True  # A run leaves the checkout unchanged.

import dst
from conformance import CASES, control_driver
from control import (
    CRASH, OBSERVE, SLEEP, TRACE, advance, audio_error, engine_event, fault, focus, pull,
    library, switch_source, transport,
)
from json_schema import ValidationError, parse
from runner import load_ledger
from sut import WIRE, Checkout, ConformanceFailure, IsolationFailure, SetupError, isolated_sut, split_command
from tlc import Tlc, default_jar, setup

HERE = Path(__file__).resolve().parent
VERIFICATION = HERE.parent / "verification"

START = transport("start")
NEXT = transport("next")
PAUSE, PLAY, TOGGLE = transport("pause"), transport("play"), transport("toggle")
AUDITION, RETURN = transport("audition"), transport("resume_autodj")
CHANGE, CHANGED = engine_event("transition"), engine_event("transition_ended")
LOSE = (fault("open"), audio_error("other"), advance(4000))
REGAIN = (fault("open", False), advance(4000), pull())


@dataclass(frozen=True)
class Model:
    directory: str
    vocabulary: frozenset  # Commands that the model describes, besides the neutral ones
    scenarios: dict  # Commands by scenario name
    constants: tuple = ()  # Bounds of the exhaustive check that a trace replaces
    breaks: tuple = ()  # Values of Break that must violate an invariant
    faults: tuple = ()  # (fault of the fake, scenario): the model must reject it
    defects: tuple = ()  # (test ID, scenario): its last command shows the defect


_MAIN = {"start", "play", "pause", "resume", "toggle", "audio_pull", "advance"}
_FOCUS = {
    "interruption_began", "interruption_ended", "observation_started", "observation_delayed",
    "observation_failed", "observation_lost", "focus_lost_permanently", "output_became_noisy",
}
NEUTRAL = {"observe", "fault"}

def library_steps(*actions):
    return tuple(map(library, actions))


MODELS = {
    "LibraryListPort": Model(
        "library_list", frozenset({
            "scan_begin", "scan_empty", "scan_partial", "scan_publish", "label", "bars",
            "folder_label", "undo_label", "analysis_claim", "analysis_fail", "analysis_done",
            "reset_analysis", "startup",
        }),
        scenarios={
            "baseline": (fault("media_files"), library("scan_begin"), fault("media_files", False),
                         *library_steps("scan_partial", "scan_empty", "scan_begin", "scan_publish")),
            "edits": library_steps("scan_begin", "label", "scan_publish", "scan_begin",
                                   "folder_label", "scan_publish", "scan_begin", "bars",
                                   "scan_publish", "scan_begin", "undo_label", "scan_publish"),
            "overlap": library_steps("scan_begin", "scan_begin", "scan_publish", "scan_publish"),
            "retry": library_steps("scan_begin", "analysis_claim", "analysis_fail",
                                   "analysis_claim", "scan_begin", "analysis_claim", "analysis_done"),
            "reset": library_steps("bars", "label", "reset_analysis", "startup", "scan_begin",
                                   "analysis_claim", "scan_begin", "analysis_claim", "analysis_done"),
        },
        breaks=("stale_row", "false_baseline", "old_scan"),
        faults=(("stale_row", "edits"), ("false_baseline", "baseline"),
                ("retry_loop", "retry"), ("purge_manual", "reset")),
    ),
    "TransportPhase": Model(
        "transport_phase", frozenset(_MAIN | {"audio_sleep", "audio_error", "ended"}),
        constants=(("MaxPresses", 1000), ("MaxLosses", 0)),
        scenarios={
            "phases": (
                START, pull(), TOGGLE, pull(), PLAY, pull(), fault("stall"), pull(),
                fault("stall", False), pull(), PAUSE, pull(), SLEEP, PLAY, pull(),
                engine_event("ended"), PLAY, pull(),
            ),
            "loss": (START, pull(), *LOSE, PAUSE, PLAY, advance(4000), *REGAIN),
            "failed_start": (fault("open"), START, TOGGLE, pull()),
            "lock_miss_lost": (
                START, pull(), fault("open"), advance(4000), fault("open", False), advance(4000),
                fault("render_lock_miss"), pull(), fault("render_lock_miss", False), pull(),
            ),
            "lock_miss_reopening": (
                START, pull(), audio_error("other"), advance(4000),
                fault("render_lock_miss"), pull(), fault("render_lock_miss", False), pull(),
            ),
        },
        faults=(
            ("toggle_ignored", "phases"), ("pause_hides_loss", "loss"),
            ("open_failure_hidden", "failed_start"),
            ("miss_recovers", "lock_miss_lost"),
        ),
    ),
    "Audition": Model(
        "audition", frozenset(_MAIN | {"audition", "audition_again", "resume_autodj"}),
        scenarios={
            "from_playing": (
                START, pull(), AUDITION, pull(), TOGGLE, transport("audition_again"), pull(),
                RETURN, pull(), PAUSE,
            ),
            "from_paused": (START, pull(), PAUSE, pull(), AUDITION, pull(), RETURN, pull()),
            "refused": (
                START, pull(), PAUSE, fault("media_files"), AUDITION, PLAY, AUDITION, pull(),
            ),
            "first": (AUDITION, pull(), RETURN, pull()),
        },
        faults=(("main_not_frozen", "from_playing"), ("resume_keeps_pause", "from_paused")),
    ),
    "ManualNextPort": Model(
        "manual_next", frozenset(
            _MAIN | {"next", "switch_source", "transition", "transition_ended", "audio_error"}),
        constants=(("MaxIndex", 1000),),
        breaks=("keeps_request", "applies_twice", "next_resumes"),
        scenarios={
            "playing": (START, pull(), NEXT, NEXT, pull(), pull(), NEXT, pull()),
            "paused": (START, pull(), PAUSE, NEXT, NEXT, pull(), NEXT, PLAY, pull()),
            "not_ready": (
                START, pull(), fault("execution"), NEXT, pull(), NEXT, pull(),
                fault("execution", False), pull(), pull(), pull(),
            ),
            "lost": (START, pull(), *LOSE, NEXT, *REGAIN, NEXT, pull()),
            "natural_change": (START, pull(), CHANGE, NEXT, CHANGED, pull(), NEXT, pull()),
        },
        faults=(("next_twice", "playing"), ("next_resumes", "paused")),
    ),
    "AudioFocusPort": Model(
        "audio_focus", frozenset(
            _MAIN | _FOCUS | {"next", "audition", "resume_autodj", "ended"}),
        breaks=("noisy_keeps_owed", "lost_keeps_owed", "audition_ignores"),
        scenarios={
            "resumes": (
                START, pull(), focus("interruption_began"), pull(), NEXT,
                focus("interruption_ended"), pull(),
            ),
            "user_cancels": (
                START, pull(), focus("interruption_began"), PAUSE, focus("interruption_ended"),
            ),
            "observation_cancels": (
                START, pull(), focus("interruption_began"), focus("observation_lost"),
                focus("interruption_ended"),
            ),
            "removed_output": (
                START, pull(), focus("output_became_noisy"), focus("interruption_ended"), PLAY,
                pull(), focus("focus_lost_permanently"), focus("interruption_ended"),
            ),
            "call_during_audition": (START, pull(), AUDITION, pull(), focus("interruption_began")),
            "removal_during_audition": (
                START, pull(), AUDITION, pull(), focus("output_became_noisy")),
            "removal_during_call": (
                START, pull(), focus("interruption_began"), focus("output_became_noisy")),
        },
        faults=(
            ("user_pause_keeps_owed", "user_cancels"), ("lost_keeps_owed", "observation_cancels"),
            ("audition_ignores_call", "call_during_audition"),
            ("audition_ignores_call", "removal_during_audition"),
            ("noisy_keeps_owed", "removal_during_call"),
        ),
    ),
    "StreamSleepPort": Model(
        "stream_sleep", frozenset(_MAIN | {"audio_sleep", "audio_error"}),
        constants=(("MaxGen", 1000),),
        breaks=("sleeps_early", "ignores_dormant_error", "play_leaves_asleep", "lost_before_reopening"),
        scenarios={
            "sleeps": (
                START, pull(), PAUSE, SLEEP, pull(), SLEEP, pull(), advance(60000), PLAY, pull(),
            ),
            "loss": (START, pull(), *LOSE, advance(4000), *REGAIN, PAUSE, pull(), SLEEP),
            "error_at_sleep": (START, pull(), PAUSE, pull(), audio_error("other"), SLEEP),
            "dormant_error": (START, pull(), PAUSE, pull(), SLEEP, audio_error("other")),
            "dormant_error_no_device": (
                START, pull(), PAUSE, pull(), SLEEP, fault("open"),
                audio_error("stream_invalidated"),
            ),
            "lock_miss_lost": (
                START, pull(), fault("open"), advance(4000), fault("open", False), advance(4000),
                fault("render_lock_miss"), pull(), fault("render_lock_miss", False), pull(),
            ),
            "lock_miss_reopening": (
                START, pull(), audio_error("other"), advance(4000),
                fault("render_lock_miss"), pull(), fault("render_lock_miss", False), pull(),
            ),
        },
        faults=(
            ("sleep_before_fade", "sleeps"),
            ("dormant_error_waits", "error_at_sleep"),
            ("dormant_error_waits", "dormant_error"),
            ("dormant_error_waits", "dormant_error_no_device"),
            ("miss_recovers", "lock_miss_lost"), ("miss_recovers", "lock_miss_reopening"),
        ),
    ),
    "SourceSwitch": Model(
        "source_switch", frozenset(
            {"start", "next", "audio_pull", "switch_source", "crash_restart"}),
        constants=(("InitialActive", '{"normal"}'),),
        scenarios={
            "switch": (START, pull(), switch_source(1), pull(), NEXT, pull(), pull()),
            "failed_switch": (
                START, pull(), fault("persistence"), switch_source(1), fault("persistence", False),
                NEXT, pull(), pull(),
            ),
            "retried_switch": (
                START, pull(), fault("persistence"), switch_source(1), fault("persistence", False),
                switch_source(1), NEXT, pull(), pull(),
            ),
            "switch_back": (START, pull(), switch_source(1), switch_source(0), NEXT, pull()),
            "crash_after_switch": (
                START, pull(), switch_source(1), NEXT, pull(), CRASH, OBSERVE, START, pull()),
            "crash_after_failure": (
                START, pull(), fault("persistence"), switch_source(1), CRASH, OBSERVE),
        },
        faults=(
            ("stale_prepared", "switch"), ("switch_on_failure", "crash_after_failure"),
            ("switch_unsaved", "crash_after_switch"),
        ),
    ),
}


# Traces

class Unusable(ConformanceFailure):
    """A trace that says nothing about the player: incomplete, or outside the model."""


def read_trace(path):
    """Read an NDJSON trace file."""
    try:
        events = [parse(line) for line in Path(path).read_text(encoding="utf-8").splitlines()]
        for event in events:
            TRACE.validate(event)
    except (OSError, ValueError, ValidationError) as error:
        raise Unusable(f"{path}: {error}") from error
    return events


def _operation(command):
    return command.get("action") or command.get("event") or command["kind"]


def convert(model, events):
    """Return the events of a trace as the records that TraceSteps.tla describes."""
    if not events:
        raise Unusable("the trace is empty")
    records, before = [], {}
    pending_error = None
    for number, event in enumerate(events, 1):
        data = event["data"]
        command, snapshot = data.get("command"), data.get("snapshot")
        if event["seq"] != number or event["run_id"] != events[0]["run_id"]:
            raise Unusable(f"event {number} is missing or belongs to another run")
        if command is None or snapshot is None or data.get("dropped") != 0:
            raise Unusable(f"event {number} is incomplete or follows a lost event")
        operation = _operation(command)
        if operation not in MODELS[model].vocabulary | NEUTRAL:
            raise Unusable(f"{model} does not describe {operation}, event {number}")
        if model == "LibraryListPort":
            if operation == "fault" and command.get("port") != "media_files":
                raise Unusable("LibraryList only models MediaFiles faults")
            try:
                WIRE.validate(command, "control_command")
                WIRE.validate(snapshot.get("library"), "library_snapshot")
            except ValidationError as error:
                raise Unusable(f"invalid library step: {error}") from error
            records.append({"op": operation, "outcome": event["ev"], "actor": event["actor"],
                            "enabled": command.get("enabled", False), "lib": snapshot["library"]})
            continue
        main = [snapshot["main_frames"], snapshot["main_polls"], snapshot["index"]]
        if operation == "audio_error" and command["error"] in ("other", "stream_invalidated"):
            if pending_error != "stream_invalidated":
                pending_error = command["error"]
        elif operation == "audio_pull" and event["ev"] == "accepted" and pending_error == "other":
            pending_error = None
        records.append({
            "pendingError": pending_error is not None,
            "op": operation, "outcome": event["ev"],
            "error": command.get("error", ""), "port": command.get("port", ""),
            "enabled": command.get("enabled", False),
            "missed": snapshot["render_lock_misses"] > before.get("misses", 0),
            "mainMoved": main != before.get("main", main),
            "auditionEngine": snapshot["audition_frames"] is not None,
            **{name: snapshot[name] for name in (
                "phase", "intent", "output", "audition", "finished", "index", "pending",
                "in_flight", "source", "current_source")},
        })
        if snapshot["output"] in ("lost", "reopening") or snapshot["phase"] == "idle":
            pending_error = None
        before = {"misses": snapshot["render_lock_misses"], "main": main}
    return records


def _tla(value):
    if isinstance(value, bool):
        return str(value).upper()
    if isinstance(value, dict):
        return "[" + ", ".join(f"{name} |-> {_tla(item)}" for name, item in value.items()) + "]"
    if isinstance(value, (list, tuple)):
        return "<<" + ",\n  ".join(map(_tla, value)) + ">>"
    return json.dumps(value)  # Every string comes from an enumeration of the wire schema.


# TLC

def _configuration(model, invariants=None, **constants):
    """The model's own configuration with other constants, and with other invariants if given."""
    text = (VERIFICATION / MODELS[model].directory / f"{model}.cfg").read_text(encoding="utf-8")
    for name, value in constants.items():
        text, count = re.subn(rf"(?m)^(.*\b{name} = ).*$", lambda match: match[1] + str(value), text)
        if count != 1:
            raise SetupError(f"{model}.cfg does not set {name} once")
    if invariants:
        text, count = re.subn(r"(?m)^INVARIANTS\n(?:  .*\n?)+", f"INVARIANTS\n  {invariants}\n", text)
        if count != 1:
            raise SetupError(f"{model}.cfg does not have one list of invariants")
    return text if "CHECK_DEADLOCK" in text else text.rstrip() + "\nCHECK_DEADLOCK FALSE\n"


def _replay(tlc, model, traces, invariants=None):
    directory = VERIFICATION / MODELS[model].directory
    data = f"---- MODULE TraceData ----\nTraces == {_tla(traces)}\n====\n"
    config = _configuration(model, invariants, **dict(MODELS[model].constants))
    config = config.replace("SPECIFICATION Spec", "SPECIFICATION TraceSpec")
    files = [
        directory / f"{model}.tla", directory / f"{model}Trace.tla", HERE / "TraceSteps.tla",
        ("TraceData.tla", data),
    ]
    return tlc.check(f"{model}Trace", files, config)


def accepts(tlc, model, records):
    """Whether the model has a behaviour with these records."""
    return _replay(tlc, model, [records], "NotAccepted").violated == "NotAccepted"


def first_rejected(tlc, model, records):
    """The number of the first event that the model cannot follow. The trace is rejected."""
    accepted, rejected = 0, len(records)
    while rejected - accepted > 1:
        middle = (accepted + rejected) // 2
        if accepts(tlc, model, records[:middle]):
            accepted = middle
        else:
            rejected = middle
    return rejected


def broken_rule(tlc, model, traces):
    """The name of a model rule that breaks while these accepted traces replay, or None."""
    return _replay(tlc, model, traces).violated


# Runs

def record(argv, checkout, timeout, name, commands):
    """Run a scenario on a fresh SUT and return its trace."""
    with isolated_sut(argv, checkout, timeout) as sut:
        driver = control_driver(sut, run_id=name)
        for command in commands:
            driver.send(command)
        return driver.traces


def describe_rejection(tlc, model, events, records):
    number = first_rejected(tlc, model, records)
    data = events[number - 1]["data"]
    return (f"{model} has no step for event {number}: {json.dumps(data['command'])} "
            f"{events[number - 1]['ev']}\n{json.dumps(data['snapshot'])}")


class Report:
    def __init__(self):
        self.passed = True

    def add(self, accepted, outcome, name, detail=""):
        self.passed &= accepted
        print(f"{outcome} {name}", flush=True)
        if detail:
            print("    " + detail.rstrip().replace("\n", "\n    "), flush=True)


def validate(tlc, pool, argv, checkout, timeout, entries, output):
    """Record and check every scenario and every fixed seed that has a model."""
    report = Report()
    jobs = []
    for model, entry in MODELS.items():
        defects = {name: test_id for test_id, name in entry.defects}
        for name, commands in entry.scenarios.items():
            jobs.append((model, name, entries.get(defects.get(name)),
                         lambda n=name, c=commands: record(argv, checkout, timeout, n, c)))

    def simulate(profile, seed):
        with isolated_sut(argv, checkout, timeout) as sut:
            return dst.simulate(sut, seed, profile, known=tuple(entries)).traces

    profiles = {entry.directory: model for model, entry in MODELS.items()}
    for profile, seed in dst.fixed_seeds():
        if profile in profiles:
            jobs.append((profiles[profile], f"seed_{seed}", None,
                         lambda p=profile, s=seed: simulate(p, s)))

    def run(job):
        model, name, expected, make = job
        try:
            events = make()
            if output:
                write_trace(output, model, name, events)
            records = convert(model, events)
        except (ConformanceFailure, IsolationFailure) as failure:
            return None, "FAIL", str(failure)
        if accepts(tlc, model, records):
            if expected:
                return None, "XPASS", f"remove the ledger entry {expected['test_id']}"
            return records, "ACCEPT", ""
        detail = describe_rejection(tlc, model, events, records)
        # Only the last command may show the listed defect.
        if expected and accepts(tlc, model, records[:-1]):
            return None, "XFAIL", f"#{expected['issue']}: {detail}"
        return None, "REJECT", detail

    replayed = {}
    for (model, name, _, _), (records, outcome, detail) in zip(jobs, pool.map(run, jobs)):
        report.add(outcome in ("ACCEPT", "XFAIL"), outcome, f"{model}.{name}", detail)
        if records:
            replayed.setdefault(model, []).append(records)
    rules = pool.map(lambda item: broken_rule(tlc, *item), replayed.items())
    for (model, traces), rule in zip(replayed.items(), rules):
        report.add(rule is None, "PASS" if rule is None else "FAIL",
                   f"{model} rules in {len(traces)} accepted traces", rule or "")
    return report.passed


def write_trace(output, model, name, events):
    output.mkdir(parents=True, exist_ok=True)
    text = "".join(json.dumps(event) + "\n" for event in events)
    (output / f"{model}.{name}.ndjson").write_bytes(text.encode("utf-8"))


def self_check(tlc, pool, checkout, timeout):
    """Prove that the models accept a conforming player and reject broken ones."""
    fake = [sys.executable, "-B", str(HERE / "fake_sut.py")]
    passed = validate(tlc, pool, [*fake, "none"], checkout, timeout, {}, None)
    report = Report()
    jobs = []

    def rejects(model, name, argv, edit=lambda records: records):
        def run():
            commands = MODELS[model].scenarios[name]
            records = edit(convert(model, record(argv, checkout, timeout, name, commands)))
            return not accepts(tlc, model, records)
        return run

    def last_phase(records):
        return [*records[:-1], {**records[-1], "phase": "disconnected"}]

    for model, entry in MODELS.items():
        for broken, name in entry.faults:
            jobs.append((f"{model}.{name} rejects {broken}",
                         rejects(model, name, [*fake, broken])))
        if entry.breaks:
            source = VERIFICATION / entry.directory / f"{model}.tla"
            jobs.append((f"{model} holds", lambda m=model, s=source: tlc.check(
                m, [s], _configuration(m)).violated is None))
            for broken in entry.breaks:
                jobs.append((f"{model} breaks with {broken}", lambda m=model, s=source, b=broken:
                             tlc.check(m, [s], _configuration(m, Break=f'"{b}"')).violated))
    jobs.append(("TransportPhase.phases rejects an edited phase",
                 rejects("TransportPhase", "phases", [*fake, "none"], last_phase)))
    jobs.append(("TransportPhase.phases rejects a missing command",
                 rejects("TransportPhase", "phases", [*fake, "none"], lambda records: records[:2] + records[3:])))
    for (name, _), held in zip(jobs, pool.map(lambda job: job[1](), jobs)):
        report.add(bool(held), "PASS" if held else "FAIL", name)
    return passed and report.passed


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--sut", metavar="COMMAND", help="record and check the traces of this SUT")
    mode.add_argument("--trace", metavar="FILE", help="check an NDJSON trace (needs --model)")
    mode.add_argument("--self-check", action="store_true",
                      help="check that the models accept a conforming fake and reject broken ones")
    mode.add_argument("--setup", action="store_true", help="download the pinned TLC")
    parser.add_argument("--model", choices=MODELS, help="model for --trace")
    parser.add_argument("--xfail", metavar="LEDGER", default=HERE / "xfail.json",
                        help="expected-failure ledger (default: xfail.json beside this script)")
    parser.add_argument("--repo-root", metavar="DIR", default=".",
                        help="Git checkout that no run may change (default: current directory)")
    parser.add_argument("--output", metavar="DIR", type=Path, help="keep the recorded traces here")
    parser.add_argument("--jar", type=Path, default=default_jar(), help="TLC 1.7.4 (default: %(default)s)")
    parser.add_argument("--java", default="java", help="Java executable")
    parser.add_argument("--jobs", type=int, default=min(8, cpu_count() or 2), help="concurrent runs")
    options = parser.parse_args(arguments)
    if (options.trace is None) != (options.model is None):
        parser.error("--trace and --model go together")
    try:
        if options.setup:
            setup(options.jar)
            print("TLC 1.7.4 ready")
            return 0
        tlc = Tlc(options.jar, options.java)
        if options.trace:
            events = read_trace(options.trace)
            records = convert(options.model, events)
            if not accepts(tlc, options.model, records):
                print("REJECT " + describe_rejection(tlc, options.model, events, records))
                return 1
            rule = broken_rule(tlc, options.model, [records])
            print("ACCEPT" if rule is None else f"REJECT {options.model} breaks {rule}")
            return 0 if rule is None else 1
        with ThreadPoolExecutor(options.jobs) as pool:
            checkout = Checkout(options.repo_root)
            if options.self_check:
                return 0 if self_check(tlc, pool, checkout, 30) else 1
            entries = load_ledger(options.xfail, CASES)
            argv = split_command(options.sut)
            return 0 if validate(tlc, pool, argv, checkout, 30, entries, options.output) else 1
    except ConformanceFailure as failure:
        print(f"FAIL {failure}")
        return 1
    except SetupError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.exit(main())

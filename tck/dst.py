"""Seeded simulation (DST): random command sequences with rules that hold after every step.

A seed, a profile and a step count always give the same commands for the same SUT. The next
command depends on the last snapshot, so that the harness delivers only what a device, the
operating system or a user could do at that moment.
"""

import json
import random
from dataclasses import dataclass, field
from pathlib import Path

import dst_import
import dst_tags
from conformance import CapabilityNotDeclared, control_driver, import_driver, tags_driver
from control import (
    CRASH, HARMLESS_ERRORS, OBSERVE, SLEEP, advance, audio_error, engine_event, fault, focus,
    history, library, pull, switch_source, transport,
)
from sut import ConformanceFailure, isolated_sut

ORIGINS = ("app", "session", "notification")
INTRUSIONS = ("interruption_began", "output_became_noisy", "focus_lost_permanently")
MAIN = ("index", "current_source", "main_frames", "main_polls", "plays")
STEPS = 60
SEEDS = Path(__file__).with_name("dst_seeds.json")


class DstFailure(ConformanceFailure):
    """A rule broke. The message names the seed, which reproduces the run."""


@dataclass
class World:
    """What the harness knows about the simulated device and operating system."""

    snapshot: dict = None
    faults: set = field(default_factory=set)
    heard: bool = False  # The main engine has produced sound since the start.
    failing: bool = False  # The output reported an error, and no callback has run since.

    def update(self, command, reply, faults):
        self.snapshot, self.faults = reply["snapshot"], set(faults)
        phase = self.snapshot["phase"]
        self.heard = phase == "playing" or (self.heard and phase not in ("idle", "starting"))
        if command["kind"] == "audio_error":
            self.failing |= command["error"] not in HARMLESS_ERRORS
        elif (command["kind"] == "audio_pull" and reply["outcome"] == "accepted") or phase == "idle":
            self.failing = False


# One choice of a profile: (weight, commands to choose from, when it can happen)

def _always(world):
    return True


def _transports(*actions):
    return [transport(action, origin) for action in actions for origin in ORIGINS]


def _alive(world):
    return world.snapshot["phase"] not in ("idle", "failed")


def _running(world):
    return _alive(world) and world.snapshot["output"] == "running"


def _rendering(world):
    """The active engine is in a callback that renders, with no Next still on its way to it."""
    snapshot = world.snapshot
    return (_running(world) and snapshot["phase"] in ("playing", "stalled")
            and not snapshot["finished"] and not snapshot["in_flight"])


def _main_rendering(world):
    return _rendering(world) and world.snapshot["audition"] == "idle"


def _off(port):
    return lambda world: port in world.faults


def _on(port, when=_always):
    return lambda world: port not in world.faults and when(world)


def _no_device(world):
    return "open" in world.faults


PLAYBACK = (
    (6, [transport("start")], lambda w: w.snapshot["phase"] == "idle"),
    (1, [transport("start"), transport("stop")], _always),
    (4, _transports("play", "pause", "resume", "toggle"), _always),
    (5, _transports("next"), lambda w: not w.snapshot["finished"]),
    (2, [transport("audition"), transport("audition_again")], _always),
    (2, [transport("resume_autodj")], _always),
    (14, [pull(1), pull(64), pull(480)], _always),
    (2, [SLEEP], _always),
    (2, [audio_error(error) for error in (*HARMLESS_ERRORS, "other", "stream_invalidated")], _running),
    (1, [audio_error("other"), audio_error("stream_invalidated")],
     lambda w: w.snapshot["output"] == "suspended_paused"),
    (3, [focus(event) for event in (
        *INTRUSIONS, "interruption_ended", "interruption_ended", "observation_started",
        "observation_delayed", "observation_failed", "observation_lost")], _always),
    (2, [engine_event("transition")], lambda w: _rendering(w) and w.snapshot["in_progress"] is None),
    (4, [engine_event("transition_ended")],
     lambda w: _rendering(w) and w.snapshot["in_progress"] is not None),
    (1, [engine_event("ended")],
     lambda w: _main_rendering(w) and w.snapshot["in_progress"] is None),
    (2, [advance(1), advance(900), advance(4000), advance(60000)], _always),
    (3, [switch_source(source) for source in range(3)], _always),
    (1, [fault(port) for port in ("open", "persistence", "media_files", "execution", "stall",
                                  "render_lock_miss", "overflow")], _always),
    (2, [fault(port, False) for port in ("open", "persistence", "media_files", "execution",
                                         "stall", "render_lock_miss", "overflow")], _always),
    (1, [CRASH], _always),
    (1, [OBSERVE], _always),
)

# The profiles below only use what one model describes. trace_validation.py checks their traces.
_START = (30, [transport("start")], lambda w: w.snapshot["phase"] == "idle")
_PAUSES = (4, _transports("play", "pause", "resume", "toggle"), _alive)
_RETURN = (30, [advance(4000)], lambda w: w.snapshot["phase"] == "disconnected"
           and "open" not in w.faults and w.snapshot["output"] == "lost")

PROFILES = {
    "history": (
        (4, [transport("start")], lambda w: w.snapshot["phase"] == "idle"),
        (6, [pull()], _always),
        (2, [transport("stop")], _always),
        (2, [engine_event("transition")], lambda w: _rendering(w) and w.snapshot["in_progress"] is None),
        (2, [engine_event("transition_ended")],
         lambda w: _rendering(w) and w.snapshot["in_progress"] is not None),
        (2, [transport("audition"), transport("resume_autodj")], _always),
        (2, [advance(1), advance(50)], _always),
        (2, [history("clear_log"), history("clear_counts"), history("compact")], _always),
        (1, [history("contend")], _always),
        (1, [history("fault", port=port, enabled=True) for port in
             ("log_append", "history_save", "log_read", "history_read")], _always),
        (1, [history("fault", port=port, enabled=False) for port in
             ("log_append", "history_save", "log_read", "history_read")], _always),
        (1, [history("seed_log", bytes='{"at_ms":1,"hash":"seed"}\n{"at_ms":2,"ha')], _always),
    ),
    "library_list": (
        (3, [library("scan_begin"), library("scan_publish")], _always),
        (1, [library("scan_partial"), library("scan_empty")], _always),
        (3, [library(a) for a in ("label", "bars", "folder_label", "undo_label")], _always),
        (1, [library("analysis_claim")], _always),
        (2, [library("analysis_fail"), library("analysis_done")],
         lambda w: w.snapshot.get("library", {}).get("busy")),
        (1, [library("reset_analysis"), library("startup")], _always),
    ),
    "playback": PLAYBACK,
    "transport_phase": (
        _START, _PAUSES, _RETURN,
        (8, [pull()], _always),
        (1, [SLEEP], _always),
        (1, [audio_error("xrun"), audio_error("other")], _running),
        (1, [fault("stall")], _on("stall", lambda w: w.heard)),
        (2, [fault("stall", False)], _off("stall")),
        (1, [fault("render_lock_miss")], _on("render_lock_miss")),
        (2, [fault("render_lock_miss", False)], _off("render_lock_miss")),
        (1, [fault("open")], _on("open", _alive)),
        (3, [advance(4000)], _no_device),
        (2, [fault("open", False)], _off("open")),
        (1, [engine_event("ended")], _main_rendering),
    ),
    "audition": (
        (2, [transport("start")], lambda w: w.snapshot["phase"] == "idle"),
        _PAUSES,
        (2, [transport("audition"), transport("audition_again")], _always),
        (2, [transport("resume_autodj")], _always),
        (6, [pull()], _always),
        (1, [fault("media_files")], _on("media_files", _alive)),
        (2, [fault("media_files", False)], _off("media_files")),
    ),
    "manual_next": (
        _START, _PAUSES, _RETURN,
        (6, _transports("next"), _always),
        (8, [pull()], _always),
        (1, [switch_source(1), switch_source(2)], _always),
        (1, [engine_event("transition")],
         lambda w: _main_rendering(w) and w.snapshot["in_progress"] is None),
        (4, [engine_event("transition_ended")],
         lambda w: _main_rendering(w) and w.snapshot["in_progress"] is not None),
        (1, [fault("execution")], _on("execution", _alive)),
        (2, [fault("execution", False)], _off("execution")),
        (1, [fault("open")], _on("open", _alive)),
        (3, [advance(4000)], _no_device),
        (2, [fault("open", False)], _off("open")),
    ),
    "audio_focus": (
        _START,
        (3, _transports("play", "pause", "resume", "toggle", "next"),
         lambda w: _alive(w) and not w.snapshot["finished"]),
        (6, [pull()], _always),
        (6, [focus(event) for event in (
            *INTRUSIONS, "interruption_began", "interruption_ended", "interruption_ended",
            "observation_started", "observation_delayed", "observation_failed",
            "observation_lost")], _always),
        (2, [transport("audition")], lambda w: not w.snapshot["resume_owed"]),
        (2, [transport("resume_autodj")], _always),
        (1, [engine_event("ended")], _main_rendering),
    ),
    "stream_sleep": (
        _START, _PAUSES, _RETURN,
        (8, [pull()], _always),
        (5, [SLEEP], _always),
        (2, [audio_error(error) for error in (*HARMLESS_ERRORS, "other")], _running),
        (1, [audio_error("other"), audio_error("stream_invalidated")],
         lambda w: w.snapshot["output"] == "suspended_paused"),
        (1, [advance(60000)], lambda w: w.snapshot["output"] == "suspended_paused"),
        (1, [fault("open")], _on("open", _alive)),
        (3, [advance(4000)], _no_device),
        (2, [fault("open", False)], _off("open")),
    ),
    "tags": dst_tags.CHOICES,
    "import": dst_import.CHOICES,
}


def _is_known_defect(command, world, known):
    """Leave out what makes a defect in the ledger show. Removing its entry restores it."""
    snapshot = world.snapshot
    event = command.get("event")
    return (
        ("control.audition_interruption" in known and event in INTRUSIONS
         and snapshot["audition"] == "auditioning")
        or ("control.noisy_interruption" in known and event == "output_became_noisy"
            and snapshot["resume_owed"])
        or ("control.dormant_error" in known and (
            (command["kind"] == "audio_error" and command["error"] not in HARMLESS_ERRORS
             and snapshot["output"] == "suspended_paused")
            or (command == SLEEP and world.failing)))
    )


class Commands:
    """The command source of one seed."""

    def __init__(self, seed, profile, known=()):
        # Only random() is guaranteed to give the same sequence in every Python version.
        self.random = random.Random(seed).random
        self.choices = PROFILES[profile]
        self.known = known

    def _pick(self, count):
        return int(self.random() * count)

    def next(self, world):
        while True:
            possible = [choice for choice in self.choices if choice[2](world)]
            point = self._pick(sum(weight for weight, _, _ in possible))
            for weight, commands, _ in possible:
                point -= weight
                if point < 0:
                    break
            command = commands[self._pick(len(commands))]
            if not _is_known_defect(command, world, self.known):
                return command


class Oracle:
    """Rules over a trace of any length. Each names the requirement it checks."""

    def __init__(self, known=()):
        self.known = known
        self._new_process(None)

    def _new_process(self, saved):
        self.saved = saved  # The published source. A published source has been saved.
        self.changing_from = None  # Source of the next item when a transition began.
        self.presses = 0  # Accepted Next requests that have not taken effect.
        self.items = {}
        self.lost_event = False

    def check(self, command, before, reply, faults):
        after, outcome = reply["snapshot"], reply["outcome"]
        action = command.get("action", command["kind"])
        if command["kind"] == "history" or after.get("history"):
            old, new = before.get("history") or {}, after.get("history") or {}
            if old and new and action != "crash_restart":
                self._require(new["revision"] >= old["revision"], "FP-DATA-019",
                              "history revision moved backwards")
                # The harness itself writes a seeded log.
                changed = any(new[name] != old[name] for name in ("log", "log_total", "tracks"))
                if changed and action not in ("seed_log", "seed_history"):
                    self._require(new["revision"] > old["revision"], "FP-DATA-019",
                                  f"{action} changed the history but not its revision")
                if action == "clear_log":
                    self._require(new["tracks"] == old["tracks"], "FP-DATA-017",
                                  "clearing the log changed the counts")
                if action in ("clear_counts", "clear_track"):
                    self._require(new["log"] == old["log"] and new["log_total"] == old["log_total"],
                                  "FP-DATA-017", "clearing the counts changed the log")
                if command["kind"] == "history" and action == "contend":
                    self._require(outcome != "accepted" and new["log"] == old["log"]
                                  and new["tracks"] == old["tracks"],
                                  "FP-DATA-019", "contention changed the originals")
                if before.get("audition") == "auditioning" and command["kind"] != "history":
                    self._require(new["log_total"] == old["log_total"], "FP-ORCH-016",
                                  "an audition recorded a play")
        if command["kind"] == "library":
            old, new = before.get("library"), after.get("library")
            self._require(old and new, "FP-ORCH-013", "library observation missing")
            self._require(new["scanId"] == old["scanId"] + int(action in (
                "scan_begin", "scan_partial", "scan_empty")), "FP-ORCH-013", "wrong scan ID")
            if action == "scan_partial":
                self._require(outcome == "rejected" and old["baseline"] == new["baseline"],
                              "FP-ORCH-013", "a failed scan established the baseline")
            if action not in ("label", "bars", "folder_label", "undo_label") or outcome == "rejected":
                self._require(all(old[k] == new[k] for k in ("revision", "bars", "labels")),
                              "FP-ORCH-014", "a saved edit was reverted")
            else:
                for row in range(2):
                    changed = row == 0 or action in ("folder_label", "undo_label")
                    self._require(new["revision"][row] == (max(old["revision"]) + 1 if changed
                                  else old["revision"][row]), "FP-ORCH-014", "wrong row revision")
            if action == "analysis_fail" and outcome == "accepted":
                self._require(new["failed"] and not new["busy"], "FP-ORCH-015", "failure hidden")
        for rule in (self._source, self._next_item, self._audition, self._projection, self._items,
                     self._now_playing):
            rule(action, command, outcome, before, after, faults)
        if action in ("start", "crash_restart") and outcome in ("accepted", "crashed"):
            self._new_process(after["source"])

    def _require(self, holds, requirement, rule):
        if not holds:
            raise ConformanceFailure(f"{requirement}: {rule}")

    def _source(self, action, command, outcome, before, after, faults):
        if self.saved is None:
            self.saved = before["source"]
        if action == "switch_source" and outcome == "accepted":
            # 1. The saved source is replaced before the new one is published.
            self._require("persistence" not in faults, "FP-ORCH-008",
                          "a source was published although it could not be saved")
            self._require(after["source"] == command["source"], "FP-ORCH-008",
                          "an accepted switch published another source")
            self.saved = after["source"]
        else:
            # 1 and 3. Nothing else publishes a source: not a crash, and not an old request again.
            self._require(after["source"] == self.saved, "FP-ORCH-008",
                          f"{action} changed the published source")
        if action == "switch_source":
            # 2. A failed switch changes nothing. An accepted one leaves the audible item alone.
            names = (*MAIN, "phase", "intent", "now", "in_progress", "pending")
            if outcome != "accepted":
                names += ("source", "in_flight")
            elif before["phase"] in ("idle", "failed"):
                names = ("phase", "plays")
            for name in names:
                self._require(after[name] == before[name], "FP-ORCH-008",
                              f"a switch that was {outcome} changed {name}")

    def _next_item(self, action, command, outcome, before, after, faults):
        if action in ("start", "play", "stop", "crash_restart", "audition", "audition_again"):
            if before["phase"] == "idle" or after["phase"] == "idle":
                self.presses, self.changing_from = 0, None
                return
        auditioning = before["audition"] == "auditioning"
        if action == "engine_event" and outcome == "accepted" and not auditioning:
            if command["event"] == "transition":
                self.changing_from = before["source"]
        if action == "next" and outcome in ("sent", "waiting"):
            self.presses += 1
            self._require(self.presses == 1, "FP-ORCH-005", "two requests are open at once")
        moved = after["index"] - before["index"]
        natural = command.get("event") == "transition_ended" and not auditioning
        if moved:
            # 3. One request moves the player by one item, once.
            self._require(moved == 1 and (natural or self.presses == 1), "FP-ORCH-005",
                          f"{action} moved {moved} items for {self.presses} requests")
            # 4. An item prepared for an old source never starts.
            expected = self.changing_from if natural else after["source"]
            self._require(after["current_source"] == expected, "FP-ORCH-008",
                          f"an item of source {after['current_source']} started, not {expected}")
            self.presses, self.changing_from = 0, None
        else:
            self._require(
                after["current_source"] == before["current_source"] or after["phase"] == "idle"
                or before["phase"] in ("idle", "failed"),
                "FP-ORCH-008", "the playing item changed its source")
        if not after["pending"] and not after["in_flight"]:
            self.presses = 0

    def _audition(self, action, command, outcome, before, after, faults):
        if before["audition"] == after["audition"] == "auditioning":
            for name in MAIN:
                self._require(after[name] == before[name], "FP-ORCH-006",
                              f"{action} changed {name} during an audition")
        if action == "resume_autodj" and outcome == "accepted":
            self._require(after["intent"] == "playing" and after["audition"] == "idle",
                          "FP-ORCH-007", "the return from an audition did not start playing")

    def _projection(self, action, command, outcome, before, after, faults):
        require, idle = self._require, after["audition"] == "idle"
        require(after["resume_owed"] == (after["intent"] == "interrupted_paused"),
                "FP-ORCH-010", "resume_owed does not match the intent")
        reason = {"user_paused": "user", "interrupted_paused": "interruption"}.get(after["intent"])
        require(after["pause_reason"] == reason, "FP-ORCH-001", "wrong pause_reason")
        require(not idle or after["intent"] == "playing" or after["phase"] not in
                ("playing", "stalled"), "FP-ORCH-001",
                f"{after['phase']} while the intent is {after['intent']}")
        require(after["output"] != "lost" or after["phase"] in ("disconnected", "failed", "idle"),
                "FP-ORCH-001", f"a lost output shows as {after['phase']}")
        require(after["output"] != "suspended_paused"
                or (after["phase"] == "paused" and after["intent"] != "playing" and idle),
                "FP-AUD-004", "the output sleeps while something should play")
        require((after["audition_frames"] is None) == idle, "FP-ORCH-006",
                "audition_frames does not match the audition")
        # After a failed first open, the intent shows what the user wanted.
        if before["intent"] != "playing" == after["intent"] and after["phase"] != "failed":
            allowed = ("start", "play", "resume", "toggle", "resume_autodj")
            require(action in allowed or (command.get("event") == "interruption_ended"
                                          and before["resume_owed"]),
                    "FP-ORCH-010", f"{action} started playback")
        if outcome in ("rejected", "ignored", "discarded") and action not in ("advance", "start", "play", "audition", "audition_again"):
            for name in (*MAIN, "intent", "audition", "source"):
                require(after[name] == before[name], "FP-ORCH-002",
                        f"{action} was {outcome} but changed {name}")
        if action == "audio_pull" and outcome == "accepted" and "render_lock_miss" in faults:
            require(after["silent"], "FP-AUD-003", "a missed lock left sound in the buffer")
            require(after["render_lock_misses"] == before["render_lock_misses"] + 1,
                    "FP-AUD-003", "a missed lock was not counted")
            for name in ("phase", "intent", "output", "supply"):
                require(after[name] == before[name], "FP-AUD-003",
                        f"a missed lock changed {name}")

    def _now_playing(self, action, command, outcome, before, after, faults):
        shown = after.get("now_playing")  # Only with the now_playing capability.
        if shown is None:
            return
        track = after["now"] if after["audition"] == "idle" else None
        playing = track is not None and after["phase"] == "playing"
        self._require((shown["title"], shown["playing"]) == (track or "", playing),
                      "FP-ORCH-017", f"{shown} is shown for {track} while {after['phase']}")

    def _items(self, action, command, outcome, before, after, faults):
        self.lost_event |= "overflow" in faults
        if self.lost_event and "control.overflow_state" in self.known:
            return
        if (action == "audio_pull" and outcome == "accepted" and after["audition"] == "idle"
                and after["phase"] == "playing" and "render_lock_miss" not in faults
                and "overflow" not in faults):
            key = (after["current_source"], after["index"])
            self._require(after["now"] is not None, "FP-ORCH-002", "the playing item is not shown")
            shown = self.items.setdefault(key, after["now"])
            distinct = len(set(self.items.values())) == len(self.items)
            self._require(shown == after["now"] and distinct, "FP-ORCH-002",
                          f"item {key} shows as {after['now']}")


def simulate(sut, seed, profile="playback", steps=STEPS, known=()):
    """Run one seed on a fresh SUT and return its driver. Raise DstFailure when a rule breaks."""
    commands = Commands(seed, profile, known)
    if profile == "tags":
        driver = tags_driver(sut)
    elif profile == "import":
        driver = import_driver(sut)
    else:
        driver = control_driver(sut, run_id=f"{profile}-{seed}")
    try:
        if profile == "tags":
            dst_tags.run(driver, commands, steps)
            return driver
        if profile == "import":
            dst_import.run(driver, commands, steps)
            return driver
        oracle, world = Oracle(known), World()
        world.snapshot = driver.step(OBSERVE, "snapshot", phase="idle")
        for _ in range(steps):
            command = commands.next(world)
            before = world.snapshot
            reply = driver.send(command)
            world.update(command, reply, driver.faults)
            oracle.check(command, before, reply, world.faults)
    except ConformanceFailure as failure:
        error = DstFailure(
            f"{failure}\nstep {len(driver.commands)} of seed {seed}, profile {profile}: "
            f"{json.dumps(driver.commands[-1])}"
        )
        error.driver = driver
        raise error from failure
    return driver


def fixed_seeds():
    """The regression seeds as (profile, seed) pairs."""
    profiles = json.loads(SEEDS.read_text(encoding="utf-8"))["profiles"]
    return [(profile, seed) for profile, seeds in profiles.items() for seed in seeds]


def write_artifact(directory, failure, seed, profile, steps, known):
    """Keep what reproduces a failure: the seed, the commands and the trace."""
    target = Path(directory) / f"{profile}-{seed}"
    target.mkdir(parents=True, exist_ok=True)
    driver = failure.driver

    def write(name, text):
        (target / name).write_bytes(text.encode("utf-8"))

    write("failure.json", json.dumps({
        "seed": seed, "profile": profile, "steps": steps, "known_defects": sorted(known),
        "error": str(failure),
        "reproduce": f"--dst-profile {profile} --dst-steps {steps} --dst-seeds {seed}",
    }, indent=2) + "\n")
    write("commands.ndjson", "".join(json.dumps(command) + "\n" for command in driver.commands))
    write("trace.ndjson", "".join(json.dumps(trace) + "\n" for trace in driver.traces))
    return target


def run_seeds(pairs, argv, checkout, timeout, steps, known, artifacts):
    """Run (profile, seed) pairs, print each result and return whether all passed."""
    passed = True
    for profile, seed in pairs:
        try:
            with isolated_sut(argv, checkout, timeout) as sut:
                simulate(sut, seed, profile, steps, known)
        except CapabilityNotDeclared as absence:
            print(f"SKIP dst.{profile} seed {seed}\n    {absence}", flush=True)
        except DstFailure as failure:
            passed = False
            target = write_artifact(artifacts, failure, seed, profile, steps, known)
            detail = f"{failure}\n{failure.diagnostics}".rstrip().replace("\n", "\n    ")
            print(f"FAIL dst.{profile} seed {seed}\n    {detail}\n    artifact: {target}", flush=True)
        else:
            print(f"PASS dst.{profile} seed {seed}", flush=True)
    return passed

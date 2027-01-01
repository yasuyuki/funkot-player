"""Drive the control op of a SUT and check every trace event it writes."""

from json_schema import Schema, ValidationError
from sut import WIRE, ConformanceFailure

TRACE = Schema.load("trace-envelope")
# These errors leave the output running. Every other error needs a reopen or a callback.
HARMLESS_ERRORS = ("xrun", "device_changed", "realtime_denied")


def library(action):
    return {"kind": "library", "action": action}


def history(action, **fields):
    return {"kind": "history", "action": action, **fields}


def transport(action, origin="app"):
    return {"kind": "transport", "action": action, "origin": origin}


def pull(frames=64):
    return {"kind": "audio_pull", "frames": frames}


def advance(ms):
    return {"kind": "advance", "ms": ms}


def focus(event):
    return {"kind": "media_session", "event": event}


def audio_error(error):
    return {"kind": "audio_error", "error": error}


def engine_event(event):
    return {"kind": "engine_event", "event": event}


def fault(port, enabled=True):
    return {"kind": "fault", "port": port, "enabled": enabled}


def switch_source(source):
    return {"kind": "switch_source", "source": source}


def labeling_mode(enabled):
    return {"kind": "labeling_mode", "enabled": enabled}


SLEEP = {"kind": "audio_sleep"}
OBSERVE = {"kind": "observe"}
CRASH = {"kind": "crash_restart"}


class Driver:
    """One run of a SUT that has answered the handshake.

    It also holds the gate for every scenario: no lock miss and no lost event, except while
    the scenario injects that fault.
    """

    def __init__(self, sut, run_id="run"):
        self.sut = sut
        self.run_id = run_id
        self.commands = []
        self.traces = []
        self.faults = set()
        self.snapshot = None
        self.dropped = 0
        self.misses = 0

    def send(self, command):
        """Run one command and return its reply after checking the trace and the gates."""
        self.commands.append(command)
        reply = self.sut.request("control", run_id=self.run_id, command=command)
        try:
            WIRE.validate(reply, "control_ok")
        except ValidationError as error:
            raise ConformanceFailure(f"{command} got {reply}: {error}") from error
        events = [event["data"] for event in self.sut.events if event["ev"] == "trace"]
        if not events:
            raise ConformanceFailure(f"no trace event for {command}")
        for trace in events:
            self._check_trace(command, trace)
        if (trace["ev"] != reply["outcome"] or trace["data"].get("snapshot") != reply["snapshot"]
                or trace["data"].get("dropped") != reply["dropped"]):
            raise ConformanceFailure(f"the trace of {command} differs from its reply: {trace}")
        self._check_gates(command, reply)
        self.snapshot = reply["snapshot"]
        return reply

    def _check_trace(self, command, trace):
        try:
            TRACE.validate(trace)
        except ValidationError as error:
            raise ConformanceFailure(f"invalid trace: {error}") from error
        previous = self.traces[-1]["seq"] if self.traces else 0
        if (trace["seq"] != previous + 1 or trace["run_id"] != self.run_id
                or trace["op"] != command.get("action", command["kind"])
                or trace["data"].get("command") != command):
            raise ConformanceFailure(f"trace order or identity: {trace}")
        self.traces.append(trace)

    def _check_gates(self, command, reply):
        if command["kind"] == "fault":
            (self.faults.add if command["enabled"] else self.faults.discard)(command["port"])
        if command["kind"] == "crash_restart":
            self.faults.clear()
            self.dropped = self.misses = 0
        misses = reply["snapshot"]["render_lock_misses"]
        if reply["dropped"] != self.dropped and (
                "overflow" not in self.faults or reply["dropped"] < self.dropped):
            raise ConformanceFailure(f"{command} changed dropped to {reply['dropped']}")
        if misses != self.misses and (
                "render_lock_miss" not in self.faults or misses < self.misses):
            raise ConformanceFailure(f"{command} changed render_lock_misses to {misses}")
        self.dropped = reply["dropped"]
        self.misses = misses

    def step(self, command, outcome="accepted", **expected):
        """Send a command and require its outcome and the named snapshot members."""
        reply = self.send(command)
        observed = {name: reply["snapshot"].get(name) for name in expected}
        if (outcome is not None and reply["outcome"] != outcome) or observed != expected:
            raise ConformanceFailure(
                f"{command} gave {reply['outcome']} with {observed}, "
                f"expected {outcome} with {expected}"
            )
        return reply["snapshot"]

    def play(self):
        """Start the player and let the first callback produce sound."""
        self.step(transport("start"), phase="starting", intent="playing")
        return self.step(pull(), phase="playing", plays=self.snapshot["plays"] + 1)

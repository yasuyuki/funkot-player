"""The feedback op: commands and a driver that checks every archive."""

from json_schema import ValidationError
from sut import WIRE, ConformanceFailure

LIBRARY = "library.json"
FLAGS = "flags.json"
LABELS = "labels.json"
META = "meta.json"
ALLOWLIST = (LIBRARY, FLAGS, META)

OBSERVE = {"kind": "observe"}
EXPORT = {"kind": "export"}


def install(**files):
    return {"kind": "install", "files": files}


def fault(step):
    return {"kind": "fault", "step": step}


class FeedbackDriver:
    """One run of a SUT that has answered the handshake."""

    def __init__(self, sut):
        self.sut = sut
        self.reply = None
        self.send(OBSERVE)

    def send(self, command):
        reply = self.sut.request("feedback", command=command)
        try:
            WIRE.validate(reply, "feedback_ok")
        except ValidationError as error:
            raise ConformanceFailure(f"{command} got {reply}: {error}") from error
        self.reply = reply
        return reply

    def export(self):
        return self.send(EXPORT)

"""The import op: commands, sanitizing rules, and a driver that checks every reply."""

from json_schema import ValidationError
from sut import WIRE, ConformanceFailure

SUPPORTED = ("wav", "mp3", "flac", "m4a", "ogg")
OPEN = {"kind": "open"}
OBSERVE = {"kind": "observe"}
TAKE = {"kind": "take"}
CRASH = {"kind": "crash"}


def seed(name, text):
    return {"kind": "seed", "name": name, "text": text}


def stage(share_id, name, text):
    return {"kind": "stage", "id": share_id, "name": name, "text": text}


def stage_part(share_id, name, text):
    return {"kind": "stage_part", "id": share_id, "name": name, "text": text}


def stage_legacy(name, text):
    return {"kind": "stage_legacy", "name": name, "text": text}


def finish_part(share_id):
    return {"kind": "finish_part", "id": share_id}


def in_flight(enabled):
    return {"kind": "in_flight", "enabled": enabled}


def fault(step):
    return {"kind": "fault", "step": step}


def sanitize(raw):
    """Last path component, or None when the name cannot be a file."""
    name = raw.replace("\\", "/").rsplit("/", 1)[-1].strip()
    if name in ("", ".", ".."):
        return None
    return name


def extension(name):
    """The extension Path::extension would report, or None."""
    if name.startswith(".") and name.count(".") == 1:
        return None
    if "." not in name or name.endswith("."):
        return None
    return name.rsplit(".", 1)[-1]


def supported(name):
    ext = extension(name)
    return ext is not None and ext.lower() in SUPPORTED


def destination(name, music):
    """The name a conforming import would write, or None to skip."""
    cleaned = sanitize(name)
    if cleaned is None or not supported(cleaned):
        return None
    stem, ext = cleaned.rsplit(".", 1)
    visible = stem.lstrip(".")
    if not visible:
        return None
    n = 1
    while True:
        candidate = f"{visible}.{ext}" if n == 1 else f"{visible} ({n}).{ext}"
        if candidate not in music:
            return candidate
        n += 1


class ImportDriver:
    def __init__(self, sut):
        self.sut = sut
        self.commands = []
        self.traces = []
        self.reply = None
        self.send(OBSERVE)

    def send(self, command):
        self.commands.append(command)
        reply = self.sut.request("import", command=command)
        try:
            WIRE.validate(reply, "import_ok")
        except ValidationError as error:
            raise ConformanceFailure(f"{command} got {reply}: {error}") from error
        self.traces.append({"command": command, "reply": reply})
        self.reply = reply
        return reply

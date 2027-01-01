"""The import profile of the seeded simulation.

Shares, copies in progress and crashes run against an oracle that keeps every
received file as imported, skipped or failed, and never replaces a music file.
"""

from import_ops import (
    CRASH, OBSERVE, TAKE, destination, fault, finish_part, in_flight, seed, stage,
    stage_legacy, stage_part,
)
from sut import ConformanceFailure

_NAMES = ("01.mp3", "song.flac", "photo.jpg", ".hidden.mp3", "SONG.MP3")
_IDS = ("a", "b", "c", "d")


def _always(_world):
    return True


CHOICES = (
    (8, [stage(share_id, name, f"{share_id}:{name}")
         for share_id in _IDS for name in _NAMES], _always),
    (3, [stage_legacy(name, f"legacy:{name}") for name in ("01.mp3", "old.ogg")], _always),
    (3, [stage_part(share_id, "01.mp3", "half") for share_id in _IDS], _always),
    (3, [finish_part(share_id) for share_id in _IDS], _always),
    (2, [in_flight(True), in_flight(False)], _always),
    (2, [seed("01.mp3", "original"), seed("keep.wav", "keep")], _always),
    (2, [fault("read_dir"), fault("copy"), fault(None)], _always),
    (8, [TAKE], _always),
    (2, [CRASH], _always),
    (1, [OBSERVE], _always),
)


def _files(staging):
    """Completed files waiting to be imported: <id>/<name> or a legacy flat name."""
    names = set(staging)
    files = []
    for name in sorted(names):
        if name.endswith(".part") or ".part/" in name:
            continue
        if "/" in name:
            files.append(name)
        elif not any(other.startswith(name + "/") for other in names):
            files.append(name)
    return files


class Oracle:
    def __init__(self, reply):
        self.music = dict(reply["music"])
        self.staging = set(reply["staging"])
        self.in_flight = reply["in_flight"]
        self.fault = None
        self.pending = {}

    def check(self, command, reply):
        kind = command["kind"]
        if kind == "seed":
            self.music[command["name"]] = command["text"]
        elif kind == "stage":
            path = f"{command['id']}/{command['name']}"
            self.staging.update({command["id"], path})
            self.pending[path] = (command["name"], command["text"])
        elif kind == "stage_part":
            path = f"{command['id']}.part/{command['name']}"
            self.staging.update({f"{command['id']}.part", path})
        elif kind == "stage_legacy":
            self.staging.add(command["name"])
            self.pending[command["name"]] = (command["name"], command["text"])
        elif kind == "finish_part":
            prefix = f"{command['id']}.part"
            moved = [name[len(prefix) + 1:] for name in list(self.staging)
                     if name.startswith(prefix + "/")]
            self.staging = {name for name in self.staging
                            if name != prefix and not name.startswith(prefix + "/")}
            if moved:
                self.staging.add(command["id"])
                for name in moved:
                    path = f"{command['id']}/{name}"
                    self.staging.add(path)
                    self.pending[path] = (name, "half")
        elif kind == "in_flight":
            self.in_flight = command["enabled"]
        elif kind == "fault":
            self.fault = command["step"]
        elif kind == "crash":
            self.in_flight = False
            self.fault = None
        elif kind == "take":
            self._take(reply)
        self._keep_originals(command, reply)
        self.music = dict(reply["music"])
        self.staging = set(reply["staging"])
        self.in_flight = reply["in_flight"]

    def _take(self, reply):
        before = dict(self.music)
        if self.fault == "read_dir":
            if reply["music"] != before:
                self._fail("022", "a failed listing changed a music file")
            if not reply["error"]:
                self._fail("022", "a failed listing was reported as success")
            return
        expected = dict(before)
        tracks = skipped = failed = 0
        for path in _files(self.staging):
            name, text = self.pending.get(path, (path.rsplit("/", 1)[-1], None))
            dest = destination(name, expected)
            if dest is None:
                skipped += 1
                continue
            if self.fault == "copy":
                failed += 1
                continue
            expected[dest] = text if text is not None else expected.get(dest)
            tracks += 1
        if any(before[name] != reply["music"].get(name) for name in before):
            self._fail("021", "an existing music file was replaced")
        counted = (reply["result"]["tracks"] + reply["result"]["skipped"]
                   + reply["result"]["failed"])
        waiting = len(_files(self.staging))
        if counted != waiting:
            self._fail("021", f"take counted {counted} of {waiting} waiting files")
        if self.fault == "copy" and reply["result"]["failed"] != failed:
            self._fail("022", "a failed copy was not counted")
        if not self.in_flight:
            live = [name for name in reply["staging"]
                    if name.endswith(".part") or ".part/" in name]
            if live:
                self._fail("022", f"idle take left {live}")
        live_before = [name for name in self.staging
                       if name.endswith(".part") or ".part/" in name]
        if self.in_flight and live_before:
            live_after = [name for name in reply["staging"]
                          if name.endswith(".part") or ".part/" in name]
            if not live_after:
                self._fail("022", "a live .part was collected")
        if reply["music"] != expected:
            self._fail("021", f"music is {reply['music']}, expected {expected}")
        self.pending = {path: item for path, item in self.pending.items()
                        if path in reply["staging"]}

    def _keep_originals(self, command, reply):
        if command["kind"] in ("take", "seed"):
            return
        for name, text in self.music.items():
            if reply["music"].get(name) != text:
                self._fail("021", f"{command['kind']} changed music file {name}")

    def _fail(self, number, rule):
        raise ConformanceFailure(f"FP-DATA-{number}: {rule}")


def run(driver, commands, steps):
    oracle = Oracle(driver.reply)
    world = type("World", (), {"snapshot": driver.reply})()
    # Cover a live copy, an idle leftover and a crash before the random steps.
    prologue = (
        in_flight(True), stage_part("live", "01.mp3", "half"), TAKE,
        in_flight(False), TAKE, seed("keep.wav", "keep"),
        stage("share", "01.mp3", "shared"), CRASH, TAKE,
    )
    for command in prologue:
        reply = driver.send(command)
        oracle.check(command, reply)
        world.snapshot = reply
    for _ in range(steps):
        command = commands.next(world)
        reply = driver.send(command)
        oracle.check(command, reply)
        world.snapshot = reply

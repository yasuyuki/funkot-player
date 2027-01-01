"""A small share import that meets the contract, or breaks one named rule."""

from import_ops import destination, sanitize, supported

IMPORT_FAULTS = {
    "overwrite_existing": "a colliding name replaces the file already in the music folder",
    "skip_collision_number": "a second file with the same name is dropped",
    "import_unsupported": "an unsupported extension is copied",
    "keep_malicious_name": "a leading dot or a path separator stays in the destination",
    "delete_live_part": "a .part is removed while a copy is still running",
    "keep_idle_part": "a leftover .part stays after every copy has finished",
    "ignore_legacy": "a flat staging file is left behind",
    "destroy_on_read_fail": "a failed listing deletes the staged original",
    "dedup_same_content": "a second share of the same bytes is dropped",
}


class FakeImport:
    def __init__(self, broken):
        self.broken = broken
        self.music = {}
        self.staging = {}
        self.in_flight = False
        self.fault = None
        self.result = {"tracks": 0, "skipped": 0, "failed": 0, "in_flight": False}

    def execute(self, command):
        kind = command["kind"]
        error = None
        if kind in ("open", "observe"):
            pass
        elif kind == "crash":
            self.in_flight = False
            self.fault = None
        elif kind == "seed":
            self.music[command["name"]] = command["text"]
        elif kind == "stage":
            self.staging[f"{command['id']}/{command['name']}"] = command["text"]
        elif kind == "stage_part":
            self.staging[f"{command['id']}.part/{command['name']}"] = command["text"]
        elif kind == "stage_legacy":
            self.staging[command["name"]] = command["text"]
        elif kind == "finish_part":
            prefix = f"{command['id']}.part/"
            moved = {key[len(prefix):]: text for key, text in self.staging.items()
                     if key.startswith(prefix)}
            for key in list(self.staging):
                if key.startswith(prefix) or key == f"{command['id']}.part":
                    del self.staging[key]
            for name, text in moved.items():
                self.staging[f"{command['id']}/{name}"] = text
        elif kind == "in_flight":
            self.in_flight = command["enabled"]
        elif kind == "fault":
            self.fault = command["step"]
        elif kind == "take":
            error = self._take()
        return self._reply(error)

    def _reply(self, error):
        listing = sorted({*self.staging, *(
            key.rsplit("/", 1)[0] for key in self.staging if "/" in key)})
        return {
            "error": error,
            "result": dict(self.result),
            "music": dict(self.music),
            "staging": listing,
            "in_flight": self.in_flight,
        }

    def _take(self):
        self.result = {"tracks": 0, "skipped": 0, "failed": 0, "in_flight": self.in_flight}
        if self.fault == "read_dir":
            if self.broken == "destroy_on_read_fail":
                self.staging.clear()
                self.music.clear()
            return "cannot read staging"
        remaining = dict(self.staging)
        tops = sorted({path.split("/", 1)[0] for path in self.staging})
        for top in tops:
            files = sorted(
                ((path, text) for path, text in self.staging.items()
                 if path == top or path.startswith(top + "/")),
                key=lambda item: item[0],
            )
            if top.endswith(".part"):
                live = self.result["in_flight"] or self.in_flight
                if live and self.broken != "delete_live_part":
                    self.result["in_flight"] = True
                    continue
                if live and self.broken == "delete_live_part":
                    pass
                elif self.broken == "keep_idle_part":
                    continue
                for path, _ in files:
                    remaining.pop(path, None)
                remaining.pop(top, None)
                continue
            if self.broken == "ignore_legacy" and "/" not in files[0][0] and len(files) == 1:
                continue
            for path, text in files:
                if path == top and any(other.startswith(top + "/") for other in self.staging):
                    continue
                name = path.rsplit("/", 1)[-1]
                dest = self._dest(name, text)
                if dest is None:
                    self.result["skipped"] += 1
                    continue
                if self.fault == "copy":
                    self.result["failed"] += 1
                    continue
                self.music[dest] = text
                self.result["tracks"] += 1
            for path, _ in files:
                remaining.pop(path, None)
            remaining.pop(top, None)
        self.staging = remaining
        return None

    def _dest(self, name, text):
        cleaned = sanitize(name) or name
        if self.broken == "keep_malicious_name":
            if supported(cleaned) or supported(cleaned.lstrip(".")):
                return name
            return None
        if self.broken == "import_unsupported" and not supported(cleaned):
            return cleaned
        dest = destination(name, self.music)
        if dest is None:
            return None
        plain = destination(name, {})
        if plain in self.music:
            if self.broken == "overwrite_existing":
                return plain
            if self.broken == "skip_collision_number":
                return None
            if self.broken == "dedup_same_content" and self.music.get(plain) == text:
                return None
        return dest

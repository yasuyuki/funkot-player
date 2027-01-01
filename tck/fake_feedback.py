"""A small feedback exporter that meets the contract, or breaks one rule named as its fault."""

import io
import json
import zipfile

LIBRARY = "library.json"
FLAGS = "flags.json"
LABELS = "labels.json"
META = "meta.json"
ALLOWLIST = (LIBRARY, FLAGS, META)
EMPTY = "{}"
META_JSON = json.dumps({
    "version_name": "test", "version_code": 1, "funkot_core_git": "",
    "device_model": "", "sent_at": "",
})

FEEDBACK_FAULTS = {
    "includes_labels": "the archive contains labels.json",
    "corrupt_as_empty": "a damaged source map is exported as empty",
    "unknown_flag_accepted": "an unknown flags.json key is exported",
    "partial_dest_left": "a failed write leaves the final archive name",
    "missing_as_corrupt": "an absent source map is refused",
}


def _load_map(text, unknown_ok):
    value = json.loads(text)
    if not isinstance(value, dict):
        raise ValueError("not a map")
    if not unknown_ok:
        for entry in value.values():
            if isinstance(entry, dict) and set(entry) - {
                "intro_bars", "outro_structure_bars", "funkot",
                "count", "last_flagged_ms", "verdict", "labeled_at_ms",
            }:
                raise ValueError("unknown key")
    return value


class FakeFeedback:
    def __init__(self, broken):
        self.broken = broken
        self.files = {}
        self.fault = None
        self.dest = None
        self.entries = []
        self.archive = {}
        self.error = None

    def execute(self, command):
        self.error = None
        kind = command["kind"]
        if kind == "install":
            self.files = dict(command["files"])
            self.dest = None
            self.entries, self.archive = [], {}
        elif kind == "fault":
            self.fault = command["step"]
        elif kind == "export":
            self._export()
        return self.observe()

    def observe(self):
        return {
            "error": self.error,
            "dest_exists": self.dest is not None,
            "entries": list(self.entries),
            "archive": dict(self.archive),
            "files": dict(self.files),
        }

    def _source(self, name, unknown_ok):
        if name not in self.files:
            if self.broken == "missing_as_corrupt":
                raise ValueError(f"{name} missing")
            return EMPTY
        try:
            _load_map(self.files[name], unknown_ok)
        except ValueError:
            if self.broken == "corrupt_as_empty":
                return EMPTY
            raise
        return self.files[name]

    def _export(self):
        try:
            library = self._source(LIBRARY, unknown_ok=False)
            flags_unknown_ok = self.broken == "unknown_flag_accepted"
            flags = self._source(FLAGS, unknown_ok=flags_unknown_ok)
            self._source(LABELS, unknown_ok=False)
        except ValueError as error:
            self.error = str(error) or "unreadable"
            self.dest = None
            self.entries, self.archive = [], {}
            return
        entries = [LIBRARY, FLAGS, META]
        archive = {LIBRARY: library, FLAGS: flags, META: META_JSON}
        if self.broken == "includes_labels":
            entries.append(LABELS)
            archive[LABELS] = self.files.get(LABELS, EMPTY)
        payload = io.BytesIO()
        with zipfile.ZipFile(payload, "w") as archive_zip:
            for name in entries:
                archive_zip.writestr(name, archive[name])
        if self.fault == "write":
            self.error = "write failed"
            if self.broken == "partial_dest_left":
                self.dest = payload.getvalue()[:8]
                self.entries, self.archive = entries, archive
            else:
                self.dest = None
                self.entries, self.archive = [], {}
            return
        self.dest = payload.getvalue()
        self.entries, self.archive = entries, archive

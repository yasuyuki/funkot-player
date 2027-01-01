"""The tags profile of the seeded simulation.

Random edits run against scans, a changing year, restarts, other writers and failing saves. The
Oracle keeps what the player last read, and compares every reply with the rules in tags.py.
"""

import json

import tags
from sut import ConformanceFailure
from tags import BACKUP, OBSERVE, OPEN, STORE, clock, fault, patch, publish, replace, track, write

# Commands with a "sim" member are templates. Oracle.resolve() turns them into commands.
_COPY = track("copy.mp3", "h1", ["Funkot", "Pop"], [("recording", "2024")])
_INDEXES = [
    publish(track("a.mp3", "h1", ["Funkot", "Pop"], [("recording", "2024")]), _COPY,
            track("b.mp3", "h2", [], [("generic", "2027")]), track("c.mp3", None)),
    publish(track("a.mp3", "h1", ["Funkot"], [("recording", "2024")], "pending"), _COPY,
            track("b.mp3", "h2", ["2024", "kota"], [("recording", "2020-13"), ("release", "2021")]),
            track("c.mp3", "h3", ["Pop"], [("original", "1999")])),
    publish(track("a.mp3", "h1", [f"g{i}" for i in range(tags.LIMIT - 1)]),
            track("b.mp3", "h2", ["Pop"], [("generic", "2020"), ("generic", "2021")], "error"),
            track("c.mp3", "h3", ["Pop"], [("generic", "2020\n2021"), ("release", "2022")])),
]
_TARGETS = [["a.mp3"], ["b.mp3"], ["c.mp3"], ["a.mp3", "copy.mp3"], ["b.mp3", "a.mp3"],
            ["a.mp3", "b.mp3", "c.mp3"]]
_PATCHES = [
    patch(add=["FUNKOT"]), patch(add=["Kota"]), patch(add=["Cafe\u0301", "2024"]),
    patch(add=["pop"], remove=["Funkot"]), patch(remove=["Pop"]), patch(remove=["kota", "2024"]),
    patch(2022), patch("unset"), patch("auto"), patch(2023, add=["Kota"], remove=["G1"]), patch(),
]
_BAD_PATCHES = [patch(999), patch(add=["x", "a\nb"]), patch(add=["Kota"], remove=["KOTA"]),
                patch(add=["a" * 129])]
_V1 = {"schema_version": 1, "tracks": {
    "h1": {"year": {"mode": "unset"}, "manual_additions": [{"kind": "custom", "value": "Old"}]},
    "h2": {"suppressed_auto_tags": [{"kind": "genre", "value": "Pop"}]}}}


def _edits(targets, patches, **options):
    return [{"sim": "edit", "targets": paths, "patch": change, **options}
            for paths in targets for change in patches]


def _always(world):
    return True


CHOICES = (
    (20, _edits(_TARGETS, _PATCHES), _always),
    (2, _edits(_TARGETS, _BAD_PATCHES), _always),
    (2, _edits(_TARGETS, _PATCHES, outdated=True), _always),
    (1, _edits([["a.mp3", "none.mp3"], ["b.mp3", "c.mp3"]], _PATCHES, wrong_hash=True), _always),
    (30, [_INDEXES[0]], lambda w: not w.snapshot["ready"]),
    (3, _INDEXES, _always),
    (2, [clock(year) for year in (2026, 2027, 2023)], _always),
    (2, [OPEN], _always),
    (30, [OPEN], lambda w: w.snapshot["store_status"] not in ("ready", "missing")
     and w.readable()),
    (2, [fault(step) for step in ("lock", "read", "backup", "write", "replace")], _always),
    (4, [fault(None)], lambda w: w.fault),
    (1, [{"sim": "their_edit"}], _always),
    (1, [{"sim": "old_file"}], _always),
    (1, [write(STORE, "{"), write(STORE, '{"schema_version": 3}')], _always),
    (6, [{"sim": "old_file"}], lambda w: not w.readable()),
    (1, [write(BACKUP, "another copy"), write(BACKUP, None)], _always),
    (1, [replace("a.mp3", "other"), replace("a.mp3", "h1"), replace("b.mp3", None)], _always),
    (1, [OBSERVE], _always),
)


class Oracle:
    """What a player that keeps the rules would show and save after each command."""

    def __init__(self, reply):
        self.snapshot = reply["snapshot"]
        self.files, self.music, self.index = {}, {}, {}
        self.fault, self.year, self.ready = None, 2026, False
        self.outdated = "none"
        self.old_files = 0
        self._read()

    def readable(self):
        return tags.parse_document(self.files.get(STORE))[1] is not None

    def _read(self):
        self.status, self.document = tags.parse_document(self.files.get(STORE))
        if self.fault == "read":
            self.status, self.document = "io_error", None

    def resolve(self, template):
        """Fill in what a command takes from the last reply."""
        if "sim" not in template:
            return template
        # Two files with one generation have the same content, so another writer takes a new one.
        if template["sim"] == "old_file":
            self.old_files += 1
            return write(STORE, json.dumps({**_V1, "generation": 1000 * self.old_files}))
        if template["sim"] == "their_edit":
            document = tags.parse_document(self.files.get(STORE))[1] or tags.empty_document()
            known = self.document["generation"] if self.document else 0
            document["generation"] = max(document["generation"], known) + 1
            record = document["tracks"].setdefault("h2", tags.empty_record())
            record["added"]["theirs"] = "Theirs"
            record["removed"].pop("theirs", None)
            return write(STORE, tags.serialize(document))
        shown = self.snapshot["tracks"]
        targets = [{"path": path, "expected_hash": "h9" if template.get("wrong_hash") else
                    shown.get(path, {}).get("content_hash") or "none"}
                   for path in template["targets"]]
        revision = self.outdated if template.get("outdated") else self.snapshot["revision"]
        return {"kind": "edit", "targets": targets, "expected_revision": revision,
                "patch": template["patch"]}

    def check(self, command, reply):
        """Follow one command, and compare the reply with the result."""
        kind, old = command["kind"], self.snapshot
        self.snapshot = reply["snapshot"]
        allowed, counts, renewed = {None}, (0, 0), None
        if kind == "open":
            self._read()
            self.index, self.ready, renewed = {}, False, True
        elif kind == "clock":
            renewed = command["year"] != self.year
            self.year = command["year"]
        elif kind == "publish":
            index = {entry["path"]: entry for entry in command["tracks"]}
            renewed = not self.ready or index != self.index
            self.index, self.ready = index, True
            self.music.update({path: entry["hash"] or "" for path, entry in index.items()})
        elif kind == "fault":
            self.fault, renewed = command["step"], False
        elif kind == "write":
            self.files[command["file"]], renewed = command["text"], False
        elif kind == "replace":
            self.music[command["path"]], renewed = command["text"], False
        elif kind == "edit":
            allowed, counts = self._edit(command, old)
            renewed = bool(counts[0]) if allowed == {None} else None
        self._compare(kind, reply, allowed, counts)
        if renewed is not None and (old["revision"] != self.snapshot["revision"]) != renewed:
            self._fail("014", f"{kind} {'kept' if renewed else 'changed'} the revision")
        if old["revision"] != self.snapshot["revision"]:
            self.outdated = old["revision"]

    def _edit(self, command, old):
        """Return the errors that are allowed, and the (changed, no_op) counts."""
        errors = set()
        if not self.ready:
            errors.add("identity_unavailable")
        if command["expected_revision"] != old["revision"]:
            errors.add("stale_revision")
        for target in command["targets"]:
            entry = self.index.get(target["path"])
            if not entry or entry["hash"] is None:
                errors.add("identity_unavailable")
            elif not entry["hash"] == target["expected_hash"] == self.music[target["path"]]:
                errors.add("identity_changed")
        if tags.edited(tags.empty_record(), command["patch"]) is None:
            errors.add("invalid_input")
        if self.document is None:
            errors.add("store_read_only")
        elif self.fault == "lock":
            errors.add("busy")
        if errors:
            return errors, (0, 0)
        # The edit reaches the file, and the player now knows what the file has.
        seen = self.document["generation"]
        self._read()
        if self.document is None:
            return {"store_read_only"}, (0, 0)
        if self.document["generation"] != seen:
            return {"stale_revision"}, (0, 0)
        hashes = {target["expected_hash"] for target in command["targets"]}
        records, changed = dict(self.document["tracks"]), 0
        for content_hash in hashes:
            before = records.get(content_hash, tags.empty_record())
            after = tags.edited(before, command["patch"])
            embedded = {}
            for entry in self.index.values():
                if entry["hash"] == content_hash:
                    embedded.update(tags.embedded_names(entry))
            if len(tags.effective_names(embedded, after)) > tags.LIMIT:
                return {"invalid_input"}, (0, 0)
            if after != before:
                records[content_hash] = after
                changed += 1
        if changed:
            original, kept = self.document["original"], self.files.get(BACKUP)
            if original is not None and (kept is not None or self.fault == "backup"):
                if kept != original:
                    return {"persist_failed"}, (0, 0)
            if original is not None:
                self.files[BACKUP] = original
            if self.fault in ("write", "replace"):
                return {"persist_failed"}, (0, 0)
            self.document = {"generation": seen + 1, "tracks": records, "original": None}
        return {None}, (changed, len(hashes) - changed)

    def _compare(self, kind, reply, allowed, counts):
        actual = (reply["changed"], reply["no_op"])
        if reply["error"] not in allowed or actual != counts:
            self._fail("014", f"{kind} gave {reply['error']} with {actual}, "
                       f"expected one of {allowed} with {counts}")
        files = dict(reply["files"])
        if counts[0]:
            saved = tags.parse_document(files.get(STORE))[1]
            if saved != self.document:
                self._fail("015", f"saved {saved}, expected {self.document}")
            self.files[STORE] = files[STORE]
        if files != {name: text for name, text in self.files.items() if text is not None}:
            self._fail("015", f"{kind} left the files as {files}, expected {self.files}")
        status = "ready" if self.status == "missing" else self.status
        shown = "ready" if reply["snapshot"]["store_status"] == "missing" else (
            reply["snapshot"]["store_status"])
        if (shown, reply["snapshot"]["ready"]) != (status, self.ready):
            self._fail("015", f"the tags show as {shown}, expected {status}")
        records = self.document["tracks"] if self.document else {}
        expected = {path: tags.view(entry, records.get(entry["hash"]), self.year)
                    for path, entry in self.index.items()}
        views = {path: tags.normal_view(view)
                 for path, view in reply["snapshot"]["tracks"].items()}
        for path in expected.keys() | views.keys():
            if views.get(path) != expected.get(path):
                self._fail("013", f"{path} shows {views.get(path)}, expected {expected.get(path)}")

    def _fail(self, number, rule):
        raise ConformanceFailure(f"FP-DATA-{number}: {rule}")


def run(driver, commands, steps):
    """Drive the player that driver has started. commands.next(world) gives the templates."""
    oracle = Oracle(driver.reply)
    for _ in range(steps):
        command = oracle.resolve(commands.next(oracle))
        oracle.check(command, driver.send(command))

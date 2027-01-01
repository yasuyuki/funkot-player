"""A small tag service that meets the contract, or breaks one rule named as its fault."""

import json

import tags
from tags import BACKUP, STORE

TAG_FAULTS = {
    # Fault: the rule it breaks
    "case_splits_tags": "names that differ in ASCII case are two tags",
    "nfc_skipped": "a decomposed name is saved as it was typed",
    "long_name_accepted": "a name of 129 characters is saved",
    "number_is_year": "the name 2024 sets the year",
    "lower_rank_hides_problem": "a release date replaces a recording date that is not valid",
    "original_year_used": "an original release date becomes the year",
    "future_year_used": "a year after the current one is shown",
    "outdated_metadata_used": "values of an older extraction are shown",
    "embedded_spelling_wins": "the spelling in the file replaces the one the user typed",
    "add_keeps_removal": "adding a removed tag leaves it excluded",
    "limit_ignores_embedded": "only the added tags count towards the limit",
    "partial_batch": "the valid targets of a refused edit are saved",
    "copies_differ": "only the edited copy of a song shows the edit",
    "no_op_saves": "an edit that changes nothing is saved",
    "replaced_file_edited": "a file with other content takes the edit",
    "music_written": "an edit writes to the music file",
    "stale_overwrites": "an edit replaces what another process saved",
    "lock_ignored": "an edit is saved while another process holds the tags",
    "failed_save_shown": "an edit that could not be saved is shown",
    "load_converts_file": "starting rewrites a schema 1 file",
    "backup_missing": "the schema 1 file is replaced without a copy",
    "backup_overwritten": "a different copy of a schema 1 file is replaced",
    "damaged_replaced": "a damaged file counts as empty",
    "damaged_hides_embedded": "a damaged file hides the embedded tags",
}


class FakeTags:
    def __init__(self, broken):
        self.broken = broken
        self.files, self.music = {}, {}
        self.fault, self.year, self.starts = None, 2026, 0
        self.edited_paths = set()
        self._open()

    def _open(self):
        self.starts += 1
        self.epoch, self.index, self.ready = 0, {}, False
        self._read()
        if self.broken == "load_converts_file" and self.document and self.document["original"]:
            self.files[STORE] = tags.serialize(self.document)

    def _read(self):
        text = self.files.get(STORE)
        self.status, self.document = tags.parse_document(text)
        if self.fault == "read":
            self.status, self.document = "io_error", None
        if self.broken == "damaged_replaced" and self.status == "corrupt":
            self.status, self.document = "ready", tags.empty_document()

    def execute(self, command):
        error, changed, no_op = None, 0, 0
        kind = command["kind"]
        if kind == "open":
            self._open()
        elif kind == "clock":
            self.year = command["year"]
        elif kind == "publish":
            index = {track["path"]: track for track in command["tracks"]}
            self.music.update({path: track["hash"] or "" for path, track in index.items()})
            if not self.ready or index != self.index:
                self.index, self.ready, self.epoch = index, True, self.epoch + 1
        elif kind in ("write", "replace"):
            files, name = ((self.files, "file") if kind == "write" else (self.music, "path"))
            files[command[name]] = command["text"]
            if command["text"] is None:
                del files[command[name]]
        elif kind == "fault":
            self.fault = command["step"]
        elif kind == "edit":
            error, changed, no_op = self._edit(command)
        return {"error": error, "changed": changed, "no_op": no_op, "snapshot": self._snapshot(),
                "files": dict(self.files), "music": dict(self.music)}

    def _revision(self):
        generation = self.document["generation"] if self.document else "read-only"
        return f"{self.starts}/{self.epoch}/{self.year}/{generation}"

    def _identity_problem(self, target):
        track = self.index.get(target["path"])
        if not track or track["hash"] is None:
            return "identity_unavailable"
        replaced = self.music.get(target["path"]) != track["hash"]
        if target["expected_hash"] != track["hash"] or (
                replaced and self.broken != "replaced_file_edited"):
            return "identity_changed"
        return None

    def _edit(self, command):
        if not self.ready:
            return "identity_unavailable", 0, 0
        if command["expected_revision"] != self._revision():
            return "stale_revision", 0, 0
        if not command["targets"]:
            return "invalid_input", 0, 0
        problems = [self._identity_problem(target) for target in command["targets"]]
        problem = next(filter(None, problems), None)
        if problem and self.broken != "partial_batch":
            return problem, 0, 0
        hashes = sorted({target["expected_hash"] for target, bad
                         in zip(command["targets"], problems) if not bad})
        change = dict(command["patch"])
        if self.broken == "number_is_year" and "2024" in change.get("add", []):
            change = {"year_change": {"mode": "set", "value": 2024}}
        if tags.edited(tags.empty_record(), change) is None and not self._accepts_long(change):
            return "invalid_input", 0, 0
        if self.document is None:
            return "store_read_only", 0, 0
        if self.fault == "lock" and self.broken != "lock_ignored":
            return "busy", 0, 0
        known = self.document
        if self.broken != "stale_overwrites":
            self._read()
            if self.document is None:
                return "store_read_only", 0, 0
            if self.document["generation"] != known["generation"]:
                return "stale_revision", 0, 0
        records = dict(self.document["tracks"])
        for content_hash in hashes:
            before = records.get(content_hash, tags.empty_record())
            after = self._edited(before, change)
            embedded = {}
            for track in self.index.values():
                if track["hash"] == content_hash and self.broken != "limit_ignores_embedded":
                    embedded.update(tags.embedded_names(track))
            if len(tags.effective_names(embedded, after)) > tags.LIMIT:
                return "invalid_input", 0, 0
            if after != before:
                records[content_hash] = after
        changed = sum(records.get(h) != self.document["tracks"].get(h) for h in hashes)
        if changed or self.broken == "no_op_saves":
            document = {"generation": self.document["generation"] + 1, "tracks": records,
                        "original": None}
            if not self._save(document):
                if self.broken == "failed_save_shown":
                    self.document = {**document, "generation": self.document["generation"]}
                return "persist_failed", 0, 0
            self.document = document
            if self.broken == "music_written":
                self.music[command["targets"][0]["path"]] += " edited"
            self.edited_paths = {target["path"] for target in command["targets"]}
        if problem:
            return problem, 0, 0
        return None, changed, len(hashes) - changed

    def _accepts_long(self, change):
        return self.broken == "long_name_accepted" and any(
            len(name) == tags.LIMIT + 1 for name in change.get("add", []))

    def _edited(self, record, change):
        if self._accepts_long(change):
            return {**record, "added": {**record["added"], **tags.by_key(change["add"])}}
        after = tags.edited(record, change)
        if self.broken == "case_splits_tags":
            after["added"] = {**record["added"], **{name: name for name in change.get("add", [])}}
        if self.broken == "nfc_skipped":
            after["added"] = {k: next((raw for raw in change.get("add", [])
                                       if tags.normalize(raw) == name), name)
                              for k, name in after["added"].items()}
        if self.broken == "add_keeps_removal":
            after["removed"] = {**record["removed"], **after["removed"]}
            after["added"] = {k: name for k, name in after["added"].items()
                              if k not in record["removed"]}
        return after

    def _save(self, document):
        original = self.document["original"]
        if original is not None and self.broken != "backup_missing":
            kept = self.files.get(BACKUP, original)
            if self.broken != "backup_overwritten" and kept != original:
                return False
            if self.fault == "backup" and BACKUP not in self.files:
                return False
            self.files[BACKUP] = original
        if self.fault in ("write", "replace"):
            return False
        self.files[STORE] = tags.serialize(document)
        return True

    def _snapshot(self):
        tracks = {path: self._view(track) for path, track in self.index.items()}
        return {"revision": self._revision(), "ready": self.ready, "store_status": self.status,
                "tracks": tracks}

    def _view(self, track):
        records = self.document["tracks"] if self.document else {}
        record = records.get(track["hash"]) if track["hash"] else None
        if self.broken == "copies_differ" and track["path"] not in self.edited_paths:
            record = None
        now = 9999 if self.broken == "future_year_used" else self.year
        shown = tags.view(self._misread(track), record, now)
        shown["metadata_status"] = "pending" if track["hash"] is None else track["metadata"]
        effective = shown["effective"]
        if self.broken == "embedded_spelling_wins":
            embedded = tags.embedded_names(track)
            effective = [(kind, embedded.get(tags.key(name), name), origin)
                         for kind, name, origin in effective]
        if self.broken == "damaged_hides_embedded" and self.document is None:
            effective = []
        shown["effective"] = [{"kind": kind, "value": value, "origin": origin}
                              for kind, value, origin in effective]
        return json.loads(json.dumps(shown))

    def _misread(self, track):
        years = track["years"]
        if self.broken == "original_year_used" and all(
                year["semantic"] == "original" for year in years):
            years = [{**year, "semantic": "release"} for year in years]
        if self.broken == "lower_rank_hides_problem":
            years = [year for year in years if tags.year_of(year["value"])]
        metadata = track["metadata"]
        if self.broken == "outdated_metadata_used" and metadata == "pending":
            metadata = "ready"
        return {**track, "years": years, "metadata": metadata}

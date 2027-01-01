"""The tags op: its commands, the rules for tags, and a driver that checks every step.

The rules say what a player must show and save. The seeded simulation compares a SUT with
them, and the fake SUT uses them. The conformance tests do not: they state literal results.
"""

import copy
import datetime
import json
import re
import unicodedata

from json_schema import Schema, ValidationError
from sut import WIRE, ConformanceFailure

STORE = "track-tags.json"
BACKUP = "track-tags.v1.json"
STORE_SCHEMA = Schema.load("track-tags")
LIMIT = 128
WHITE_SPACE = ("\t\n\v\f\r \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008"
               "\u2009\u200a\u2028\u2029\u202f\u205f\u3000")
LOWER = str.maketrans("ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz")
DATE = re.compile(
    r"([0-9]{4})(?:-([0-9]{2})(?:-([0-9]{2})(?:T([0-9]{2})(?::([0-9]{2})"
    r"(?::([0-9]{2})(?:\.[0-9]+)?)?)?(?:Z|[+-]([0-9]{2}):([0-9]{2}))?)?)?)?")

OPEN = {"kind": "open"}
OBSERVE = {"kind": "observe"}


def clock(year):
    return {"kind": "clock", "year": year}


def track(path, content_hash, genres=(), years=(), metadata="ready"):
    return {"path": path, "hash": content_hash, "metadata": metadata, "genres": list(genres),
            "years": [{"semantic": semantic, "value": value} for semantic, value in years]}


def publish(*tracks):
    return {"kind": "publish", "tracks": list(tracks)}


def write(file, text):
    return {"kind": "write", "file": file, "text": text}


def replace(path, text):
    return {"kind": "replace", "path": path, "text": text}


def fault(step):
    return {"kind": "fault", "step": step}


def patch(year=None, add=(), remove=()):
    """year is a number, "auto", "unset" or None for no change."""
    result = {}
    if year is not None:
        result["year_change"] = (
            {"mode": "set", "value": year} if isinstance(year, int) else {"mode": year})
    if add:
        result["add"] = list(add)
    if remove:
        result["remove"] = list(remove)
    return result


# The rules

def normalize(text):
    """Return the name as it is saved, or None when it cannot be a tag."""
    name = unicodedata.normalize("NFC", text.strip(WHITE_SPACE))
    if any(unicodedata.category(c) == "Cc" for c in name) or not 1 <= len(name) <= LIMIT:
        return None
    return name


def key(name):
    """Two names with one key are one tag."""
    return name.translate(LOWER)


def by_key(names):
    return {key(name): name for name in names}


def empty_record():
    return {"year": {"mode": "auto"}, "added": {}, "removed": {}}


def empty_document():
    return {"generation": 0, "tracks": {}, "original": None}


def parse_document(text):
    """Return (status, document). A document from schema 1 keeps its text as original."""
    if text is None:
        return "missing", empty_document()
    try:
        value = json.loads(text)
        version = value["schema_version"]
    except (ValueError, KeyError, TypeError):
        return "corrupt", None
    if version not in (1, 2):
        return "unsupported_schema", None
    document = {**empty_document(), "generation": value.get("generation", 0)}
    if version == 1:
        document["original"] = text
    for content_hash, saved in value.get("tracks", {}).items():
        names = [saved.get(member, []) for member in ("manual_additions", "suppressed_auto_tags")]
        if version == 1:
            names = [[tag["value"] for tag in tags] for tags in names]
        added, removed = map(by_key, names)
        document["tracks"][content_hash] = {
            "year": saved.get("year", {"mode": "auto"}), "added": added,
            "removed": {k: name for k, name in removed.items() if k not in added},
        }
        kinds = {tag["kind"] for member in ("manual_additions", "suppressed_auto_tags")
                 for tag in saved.get(member, [])} if version == 1 else set()
        if kinds - {"genre", "custom"} or any(name != normalize(name) for name in sum(names, [])):
            return "corrupt", None
    try:
        STORE_SCHEMA.validate(json.loads(serialize(document)))
    except ValidationError:
        return "corrupt", None
    return "ready", document


def serialize(document):
    return json.dumps({
        "schema_version": 2, "generation": document["generation"],
        "tracks": {content_hash: {"year": record["year"],
                                  "manual_additions": list(record["added"].values()),
                                  "suppressed_auto_tags": list(record["removed"].values())}
                   for content_hash, record in document["tracks"].items()},
    }, ensure_ascii=False)


def edited(record, change):
    """Apply a patch to one record. None means that the patch is not valid."""
    record = copy.deepcopy(record)
    names = [[normalize(name) for name in change.get(member, [])] for member in ("add", "remove")]
    if None in names[0] + names[1]:
        return None
    add, remove = map(by_key, names)
    year = change.get("year_change", record["year"])
    if add.keys() & remove.keys() or not 1000 <= year.get("value", 1000) <= 9999:
        return None
    record["year"] = year
    for name, added in add.items():
        record["added"][name] = added
        record["removed"].pop(name, None)
    for name, removed in remove.items():
        record["added"].pop(name, None)
        record["removed"].setdefault(name, removed)
    return record


def embedded_names(entry):
    if entry["hash"] is None or entry["metadata"] != "ready":
        return {}
    return by_key(name for name in map(normalize, entry["genres"]) if name)


def effective_names(embedded, record):
    """Map each key to (name, origin)."""
    shown = {k: (name, "embedded") for k, name in embedded.items() if k not in record["removed"]}
    for k, name in record["added"].items():
        shown[k] = (name, "both" if k in shown else "manual")
    return shown


def year_of(value):
    """Return the year of an embedded date, or None when the date is not valid."""
    match = DATE.fullmatch(value.strip(WHITE_SPACE))
    if not match:
        return None
    year, month, day, *time = (int(part) if part else 0 for part in match.groups())
    try:
        datetime.date(year, month or 1, day or 1)
    except ValueError:
        return None
    calendar = match[2] != "00" and match[3] != "00"
    limits = (23, 59, 59, 23, 59)
    if year < 1000 or not calendar or any(part > top for part, top in zip(time, limits)):
        return None
    return year


def automatic_year(entry, now):
    """Return (year, status). Only the best kind of date counts."""
    if entry["hash"] is None:
        return None, "missing"
    for semantic in ("recording", "generic", "release"):
        dates = [y["value"] for y in entry["years"] if y["semantic"] == semantic]
        if not dates:
            continue
        years = {year_of(part) for date in dates for part in date.split("\n")}
        if None in years:
            return None, "invalid"
        if len(years) > 1:
            return None, "conflict"
        year = years.pop()
        if year > now:
            return None, "future"
        return (year if entry["metadata"] == "ready" else None), "resolved"
    return None, "missing"


def view(entry, record, now):
    """What the player shows for one file."""
    record = record or empty_record()
    shown = effective_names(embedded_names(entry), record)
    if len(shown) > LIMIT:
        shown = effective_names({}, record)
    effective = [("tag", name, origin) for name, origin in shown.values()]
    automatic, status = automatic_year(entry, now)
    mode = record["year"]["mode"]
    if mode == "set":
        effective.append(("year", str(record["year"]["value"]), "manual"))
    elif mode == "auto" and automatic is not None:
        effective.append(("year", str(automatic), "embedded"))
    return {
        "content_hash": entry["hash"],
        "effective": sorted(effective),
        "manual": {"year": record["year"],
                   "manual_additions": sorted(record["added"].values()),
                   "suppressed_auto_tags": sorted(record["removed"].values())},
        "auto_year": automatic, "year_status": status,
        "metadata_status": "pending" if entry["hash"] is None else entry["metadata"],
    }


def normal_view(shown):
    """Reduce a view from the wire to the form that view() returns."""
    manual = shown["manual"]
    return {
        **{name: shown[name] for name in
           ("content_hash", "auto_year", "year_status", "metadata_status")},
        "effective": sorted((t["kind"], t["value"], t["origin"]) for t in shown["effective"]),
        "manual": {"year": manual["year"],
                   "manual_additions": sorted(manual["manual_additions"]),
                   "suppressed_auto_tags": sorted(manual["suppressed_auto_tags"])},
    }


class TagsDriver:
    """One run of a SUT that has answered the handshake.

    It also holds the gate for every scenario: nothing but an accepted edit changes the files of
    the player, a saved file is valid, and no step of the player changes music.
    """

    def __init__(self, sut):
        self.sut = sut
        self.commands = []
        self.traces = []
        self.music = {}
        self.reply = None
        self.send(OBSERVE)

    @property
    def revision(self):
        return self.reply["snapshot"]["revision"]

    @property
    def tracks(self):
        return self.reply["snapshot"]["tracks"]

    def send(self, command):
        self.commands.append(command)
        reply = self.sut.request("tags", command=command)
        try:
            WIRE.validate(reply, "tags_ok")
        except ValidationError as error:
            raise ConformanceFailure(f"{command} got {reply}: {error}") from error
        self.traces.append({"command": command, "reply": reply})
        before = self.reply["files"] if self.reply else {}
        self.reply = reply
        self._check_gates(command, before)
        return reply

    def _check_gates(self, command, before):
        reply, files, kind = self.reply, self.reply["files"], command["kind"]
        if kind == "publish":
            self.music.update({t["path"]: t["hash"] or "" for t in command["tracks"]})
        elif kind == "replace":
            self.music[command["path"]] = command["text"]
        music = {path: text for path, text in self.music.items() if text is not None}
        if reply["music"] != music:
            raise ConformanceFailure(f"FP-DATA-014: {kind} changed a music file")
        if files.keys() - {STORE, BACKUP}:
            raise ConformanceFailure(f"FP-DATA-015: {kind} left other files: {sorted(files)}")
        if kind == "write":
            before = {**before, command["file"]: command["text"]}
            before = {name: text for name, text in before.items() if text is not None}
        if kind == "edit" and reply["changed"]:
            if before.get(BACKUP, files.get(BACKUP)) != files.get(BACKUP):
                raise ConformanceFailure("FP-DATA-015: the copy of the old file changed")
            try:
                STORE_SCHEMA.validate(json.loads(files.get(STORE, "")))
            except ValueError as error:
                raise ConformanceFailure(f"FP-DATA-015: invalid {STORE}: {error}") from error
            return
        # A save that failed after its first step may leave the copy of the old file.
        allowed = [before]
        if kind == "edit" and reply["error"] and STORE in before and BACKUP not in before:
            allowed.append({**before, BACKUP: before[STORE]})
        if files not in allowed:
            raise ConformanceFailure(f"FP-DATA-015: {kind} changed the files without a saved edit")

    def edit(self, paths, change, error=None, counts=None, revision=None, hashes=None):
        """Edit the files at paths and require the error, or the (changed, no_op) counts."""
        hashes = hashes or {}
        targets = [{"path": path, "expected_hash": hashes.get(path) or (
            self.tracks.get(path, {}).get("content_hash") or "unknown")} for path in paths]
        shown, old = self.tracks, self.revision
        reply = self.send({"kind": "edit", "targets": targets, "patch": change,
                           "expected_revision": old if revision is None else revision})
        actual = (reply["changed"], reply["no_op"])
        if reply["error"] != error or (counts and actual != counts):
            raise ConformanceFailure(f"{self.commands[-1]} gave {reply['error']} with {actual}, "
                                     f"expected {error} with {counts}")
        if error not in (None, "stale_revision", "store_read_only") and self.tracks != shown:
            raise ConformanceFailure(f"FP-DATA-014: an edit refused as {error} changed a track")
        return reply

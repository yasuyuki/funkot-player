"""In-memory play history for the fake SUT, or one named broken rule.

The log is its bytes, as in a real store: a line that an append breaks is lost.
"""

import json

MAX_COUNT = 4294967295
KEEP = 5000


class FakeHistory:
    def __init__(self, fault):
        self.fault = fault
        self.revision = 0
        self.raw_log = b""
        self.raw_counts = b"{}"
        self.arrivals = set()
        self.faults = set()
        self.log_error = self.counts_error = None
        self.last_heard = None

    def heard(self, path, audition, now_ms):
        if path is None or (audition and self.fault != "heard_on_audition"):
            return
        previous, self.last_heard = self.last_heard, str(path)
        if self.fault == "heard_names_previous_item" and previous:
            path = previous
        self._record(str(path), now_ms)

    def execute(self, command, player):
        """Return the outcome and the error. Only a change of a store advances the revision."""
        action = command["action"]
        if action == "observe":
            return "snapshot", None
        if action == "fault":
            change = self.faults.add if command.get("enabled", True) else self.faults.discard
            change(command["port"])
        elif action == "seed_log":
            self.raw_log = command.get("bytes", "").encode("utf-8")
        elif action == "seed_history":
            self.raw_counts = command.get("bytes", "").encode("utf-8")
        elif action == "mark_arrival":
            self.arrivals.add(command["hash"])
        elif action == "saturate":
            self._save_counts({**self._counts(), command.get("hash", "sat"):
                               {"count": MAX_COUNT, "last_played_ms": player.now_ms}})
            self.revision += 1
        elif action == "contend":
            if self.fault == "busy_destroys_original":
                self._append("contend", player.now_ms)
            return "rejected", "busy"
        elif "lock" in self.faults and self.fault != f"unlocked_{action}":
            return "rejected", "busy"
        else:
            error = getattr(self, f"_{action}")(command)
            if error:
                return "rejected", error
            self.revision += 1
        return "accepted", None

    def _clear_log(self, command):
        self.raw_log = b""
        if self.fault == "clear_log_clears_counts":
            self._save_counts({})

    def _clear_counts(self, command):
        return self._clear(None)

    def _clear_track(self, command):
        return self._clear(command["hash"])

    def _clear(self, only):
        counts = self._counts()
        if counts is None or self.faults & {"history_read", "history_save"}:
            return "counts cannot be read or saved"
        cleared = {hash_ for hash_ in counts if only in (None, hash_)}
        if self.fault != "arrivals_resurrect":
            self.arrivals -= cleared
        self._save_counts({hash_: counts[hash_] for hash_ in counts if hash_ not in cleared})
        if self.fault == "clear_counts_clears_log":
            self.raw_log = b""

    def _remove(self, command):
        if "log_read" in self.faults:
            return "unreadable"
        lines = self.raw_log.splitlines(keepends=True)
        kept = [line for line in lines if (_entry(line) or {}).get("at_ms") != command["at_ms"]]
        if len(lines) - len(kept) > 1 and self.fault != "duplicate_remove_rewrites":
            return "duplicate at_ms"
        self.raw_log = b"".join(kept)

    def _compact(self, command):
        if "log_read" in self.faults:
            return "unreadable"
        if self.fault == "compact_drops_unreadable":
            self.raw_log = b"".join(
                line for line in self.raw_log.splitlines(keepends=True) if _entry(line))
        lines = self.raw_log.splitlines(keepends=True)
        while sum(_entry(line) is not None for line in lines) > KEEP:
            lines.pop(0)
        self.raw_log = b"".join(lines)

    def snapshot(self):
        counts = self._counts()
        tracks = [{"hash": hash_, **record, "title": hash_} for hash_, record in (counts or {}).items()]
        tracks.sort(key=lambda row: (-row["last_played_ms"], row["title"], row["hash"]))
        log = [entry for entry in map(_entry, self.raw_log.splitlines()) if entry]
        return {
            "revision": self.revision, "log_ok": True, "counts_ok": counts is not None,
            "partial": self._partial(), "log_error": self.log_error,
            "counts_error": self.counts_error, "log": log[::-1][:KEEP], "log_total": len(log),
            "tracks": tracks,
            "arrivals": [f"/{hash_}" for hash_ in sorted(self.arrivals - set(counts or {}))],
            "needs_compaction": False,
            "originals": {"log": list(self.raw_log), "history": list(self.raw_counts)},
        }

    def _partial(self):
        return bool(self.raw_log) and not self.raw_log.endswith(b"\n")

    def _counts(self):
        try:
            return json.loads(self.raw_counts)
        except json.JSONDecodeError:
            return None

    def _save_counts(self, counts):
        self.raw_counts = json.dumps(counts).encode("utf-8")

    def _append(self, hash_, now_ms):
        # Without the newline, the new entry becomes part of the torn line, and both are lost.
        # The line ends with a newline then, so that nothing else shows the loss.
        if self._partial() and self.fault != "truncated_append_corrupts":
            self.raw_log += b"\n"
        self.raw_log += json.dumps({"at_ms": now_ms, "hash": hash_}).encode("utf-8") + b"\n"

    def _record(self, hash_, now_ms):
        if "lock" in self.faults and self.fault != "unlocked_heard":
            self.log_error = self.counts_error = "busy"
            return
        counts = self._counts()
        log_saved = "log_append" not in self.faults
        counts_saved = counts is not None and not self.faults & {"history_read", "history_save"}
        self.log_error = None if log_saved else "injected log append failure"
        self.counts_error = None if counts_saved else "injected counts failure"
        if log_saved:
            self._append(hash_, now_ms)
        if counts_saved:
            count = counts.get(hash_, {"count": 0})["count"] + 1
            if count > MAX_COUNT:
                count = 0 if self.fault == "saturation_overflows" else MAX_COUNT
            self._save_counts({**counts, hash_: {"count": count, "last_played_ms": now_ms}})
        both = log_saved and counts_saved
        self.revision += both if self.fault == "revision_stuck_on_partial" else log_saved or counts_saved


def _entry(line):
    try:
        entry = json.loads(line)
    except ValueError:
        return None
    return entry if isinstance(entry, dict) else None

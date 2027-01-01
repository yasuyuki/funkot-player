"""Controlled failures for the two opaque library rows in the wire fixture."""


class FakeLibrary:
    def __init__(self, fault):
        self.fault = fault
        self.view = dict(scanId=0, published=0, revision=[0, 0], labels=[0, 0], bars=0,
                         baseline=False, first_seen=False, added_order=0, busy=0,
                         failed=False, analyzed=False, attempts=0, marker=False)
        self.undo = None
        self.scans = []
        self.queued = self.cold = False

    def execute(self, action, player):
        ok = self.apply(action, player)
        player.analysis_busy = self.view["busy"]
        return ("accepted", None) if ok else ("rejected", "unavailable")

    def apply(self, action, player):
        v = self.view
        if action in ("scan_begin", "scan_empty", "scan_partial"):
            v["scanId"] += 1
            if "media_files" in player.faults or action == "scan_partial":
                if self.fault == "false_baseline":
                    v["baseline"] = True
                return False
            if action == "scan_empty":
                v.update(first_seen=False, added_order=0)
            else:
                self.scans.append((v["labels"][:], v["bars"], v["revision"][:], v["scanId"]))
                if not v["added_order"]:
                    v.update(first_seen=v["baseline"], added_order=1)
                self.queued |= not self.cold and not v["analyzed"]
                self.cold = False
            v["baseline"] = True
        elif action == "scan_publish":
            if not self.scans:
                return False
            saved = self.scans.pop(0)
            if saved[3] == v["scanId"]:
                v["published"] = saved[3]
            if self.fault == "stale_row":
                v["labels"], v["bars"], v["revision"] = saved[:3]
        elif action in ("label", "folder_label", "undo_label", "bars"):
            rev = max(v["revision"]) + 1
            if action == "undo_label":
                if self.undo is None:
                    return False
                v["labels"], self.undo = self.undo, None
                v["revision"] = [rev, rev]
            elif action == "folder_label":
                self.undo = v["labels"][:]
                v.update(labels=[2, 2], revision=[rev, rev])
            else:
                v["revision"][0] = rev
                if action == "bars":
                    v["bars"] = 32
                else:
                    v["labels"][0] = 1
        elif action == "reset_analysis":
            v["marker"] = True
        elif action == "startup":
            if v["busy"]:
                return False
            self.cold = v["marker"]
            if self.cold:
                v.update(marker=False, analyzed=False, failed=False)
                self.queued = False
                if self.fault == "purge_manual":
                    v["bars"] = 0
        elif action == "analysis_claim":
            if v["busy"] or not self.queued or player.pending or player.in_flight:
                return False
            self.queued = False
            v.update(busy=1, attempts=v["attempts"] + 1)
        elif action in ("analysis_done", "analysis_fail"):
            if not v["busy"]:
                return False
            v.update(busy=0, failed=action == "analysis_fail", analyzed=action == "analysis_done")
            if self.fault == "retry_loop" and v["failed"]:
                self.queued = True
        else:
            raise ValueError(action)
        return True

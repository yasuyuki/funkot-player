"""A small player that meets the playback contract, or breaks one rule named as its fault.

fake_sut.py serves it. The checks run against it to prove that they accept a conforming
player, including the rules that the current player still breaks.
"""

import json

from control import HARMLESS_ERRORS
from fake_now_playing import project

FAULTS = {
    "stale_row": "a delayed scan reverts the saved edits",
    "false_baseline": "an unreadable folder establishes the baseline",
    "purge_manual": "reset also deletes manual corrections",
    "retry_loop": "failure requeues a song before a rescan",
    # Fault: the rule it breaks
    "stall_hidden": "a stall keeps the phase playing",
    "pause_hides_loss": "pausing replaces a lost output by paused",
    "toggle_ignored": "toggle does nothing",
    "next_twice": "a sent Next applies twice",
    "next_resumes": "Next while paused starts playing",
    "main_not_frozen": "the main engine is polled during an audition",
    "resume_keeps_pause": "the return from an audition keeps the earlier pause",
    "switch_on_failure": "a source switch is published although its save failed",
    "switch_unsaved": "a source switch is published without being saved",
    "stale_prepared": "the item prepared for the old source plays after a switch",
    "user_pause_keeps_owed": "the user's pause leaves the resumption in place",
    "lost_keeps_owed": "a lost observation leaves the resumption in place",
    "open_failure_hidden": "a failed first open looks like starting",
    "never_reopens": "a lost output is never reopened",
    "sleep_before_fade": "the output sleeps before the fade is silent",
    "sleep_shown": "a dormant output shows as disconnected",
    "miss_not_counted": "a missed render lock is not counted",
    "miss_audible": "a missed render lock leaves sound in the buffer",
    "miss_recovers": "a missed render lock still confirms that the output recovered",
    "no_progress_retry": "a failed progress save is not retried on advance",
    "drop_not_counted": "a lost event is not counted",
    "audition_ignores_call": "an interruption leaves an audition playing",
    "noisy_keeps_owed": "a removed output device leaves the resumption in place",
    "dormant_error_waits": "an error from a dormant output waits for the next look",
    "overflow_stale": "a lost event leaves the displayed item behind",
    "sleep_during_audition": "the output sleeps during an audition",
    "sleep_during_prepare": "the output sleeps while an audition is preparing",
    "resume_stays_asleep": "a failed stream resume leaves the output suspended",
    "heard_on_audition": "an audition records a play",
    "saturation_overflows": "a saturated count wraps to zero",
    "duplicate_remove_rewrites": "a duplicate timestamp is deleted",
    "arrivals_resurrect": "cleared counts restore new arrivals",
    "truncated_append_corrupts": "an append joins a truncated tail, and the new play is lost",
    "heard_names_previous_item": "a transition records the item that ended",
    "clear_log_clears_counts": "clearing the log also clears the counts",
    "clear_counts_clears_log": "clearing the counts also clears the log",
    "unlocked_clear_log": "clearing the log ignores the process lock",
    "unlocked_clear_counts": "clearing every count ignores the process lock",
    "unlocked_clear_track": "clearing the count of a track ignores the process lock",
    "unlocked_remove": "removing a log row ignores the process lock",
    "unlocked_compact": "compaction ignores the process lock",
    "unlocked_heard": "recording a play ignores the process lock",
    "compact_drops_unreadable": "compaction rewrites unreadable lines",
    "revision_stuck_on_partial": "a one-sided save leaves the revision unchanged",
    "busy_destroys_original": "a busy writer still changes the originals",
}
LABELING_FAULTS = {
    "mode_applies_at_once": "a new labeling mode changes the current playback",
    "mode_change_hidden": "a changed labeling mode shows only after the next start",
    "labels_full_tracks": "the labeling mode plays whole tracks",
    "labeling_drops_history": "the labeling mode discards the audio of earlier tracks",
    "labeling_shows_wait": "the labeling mode shows that the first track is being prepared",
    "mode_not_saved": "a restart forgets the labeling mode",
    "failed_mode_shown": "a labeling mode that could not be saved applies to the next start",
}
REOPEN_COOLDOWN_MS = 2000
STUCK_MS = 3000


class Refused(Exception):
    pass


class FakePlayer:
    def __init__(self, workdir, fault):
        self.store = workdir / "player.json"
        self.fault = fault
        self._boot()

    def _boot(self):
        saved = json.loads(self.store.read_text(encoding="utf-8")) if self.store.exists() else [0, 0, False]
        self.source, self.plays, self.labeling = saved
        self.faults = set()
        self.has_pair = False
        self.now_ms = 0
        self.dropped = self.misses = self.missed_frames = 0
        self.save_failed = False
        self._reset_playback()

    def _reset_playback(self):
        self.intent, self.supply, self.output = "ended", "idle", "running"
        self.stream = None  # None, "running" or "asleep"
        self.audition = None
        self.audition_preparing = False
        self.index = self.frames = self.polls = 0
        self.analysis_busy = 0
        self.current_source = self.next_source = self.source
        self.item = self.in_progress = None
        self.started = self.finished = self.prepared = False
        self.pending = self.in_flight = False
        self.faded = False  # The output has become silent since the last pause or play.
        self.silent = True
        self.error = None
        self.quiet_ms = 0
        self.retry_at = 0
        self.changing_to = None
        self.active_labeling = None  # The labeling mode of the current start.

    # What an observer sees

    @property
    def paused(self):
        return self.intent != "playing"

    def phase(self):
        if self.supply in ("idle", "failed"):
            return self.supply
        if self.output == "lost":
            return "disconnected"
        if self.fault == "sleep_shown" and self.output == "suspended_paused":
            return "disconnected"
        if self.supply in ("paused", "starting"):
            return self.supply
        if self.paused and self.audition is None:
            return "paused"
        if self.supply == "stalled":
            return "playing" if self.fault == "stall_hidden" else "stalled"
        return "playing"

    def snapshot(self):
        owed = self.intent == "interrupted_paused"
        return {
            "phase": self.phase(), "intent": self.intent, "supply": self.supply,
            "output": self.output,
            "audition": "idle" if self.audition is None else "auditioning",
            "resume_owed": owed,
            "pause_reason": {"user_paused": "user", "interrupted_paused": "interruption"}.get(self.intent),
            "source": self.source, "current_source": self.current_source, "index": self.index,
            "main_frames": self.frames, "main_polls": self.polls,
            "audition_frames": None if self.audition is None else self.audition["frames"],
            "plays": self.plays, "finished": self.finished, "silent": self.silent,
            "render_lock_misses": self.misses, "render_lock_missed_frames": self.missed_frames,
            "now": self.item if self.audition is None else self.audition["item"],
            "in_progress": self.in_progress if self.audition is None else None,
            "pending": self.pending, "in_flight": self.in_flight, "save_failed": self.save_failed,
            "now_playing": project(
                self.fault, self.item if self.audition is None else self.audition["item"],
                self.in_progress and self.in_progress[1], self.phase(),
                self.audition is not None or self.audition_preparing),
            "labeling": self._labeling_view(),
        }

    def _labeling_view(self):
        active, following = self.active_labeling, self.labeling
        if self.fault == "mode_change_hidden" and active is not None:
            following = active
        start = None if active is None else {
            "head_only_secs": 20 if active and self.fault != "labels_full_tracks" else None,
            "retain_history": active and self.fault != "labeling_drops_history",
            "first_track_preparing": not active or self.fault == "labeling_shows_wait",
        }
        return {"active": active, "next": following, "start": start}

    def execute(self, command):
        """Return (outcome, error) of one wire command."""
        try:
            outcome = getattr(self, "_" + command["kind"])(
                **{name: value for name, value in command.items() if name != "kind"}
            )
            return outcome or "accepted", None
        except Refused as refusal:
            return "rejected", str(refusal)

    # Transport

    def _transport(self, action, origin):
        if action == "start" or (action == "play" and self.supply == "idle"):
            return self._start()
        if action == "next":
            return self._next()
        if action in ("audition", "audition_again"):
            return self._start_audition(action)
        if action == "resume_autodj":
            return self._resume_autodj()
        if action == "stop":
            if self.supply == "failed":
                raise Refused("restart required")
            return self._reset_playback()
        if self.supply in ("idle", "failed"):
            raise Refused("not playing")
        if self.audition is not None:
            raise Refused("audition in progress")
        if action == "toggle":
            if self.fault == "toggle_ignored":
                return None
            return self._set_paused(not self.paused)
        return self._set_paused(action == "pause")

    def _start(self, cold=False):
        if self.supply != "idle":
            raise Refused("already started")
        if self.faults & {"media_files", "execution"}:
            raise Refused("cannot read the library")
        self._reset_playback()
        self.active_labeling = self.labeling
        self.intent, self.supply = "playing", "starting"
        if "open" in self.faults:
            self.supply = "starting" if self.fault == "open_failure_hidden" else "failed"
            raise Refused("open failed")
        self.stream = "running"
        if cold:
            self.intent, self.supply = "user_paused", "paused"
        self._prepare()

    def _set_paused(self, paused):
        if paused == self.paused:
            if paused and self.intent == "interrupted_paused" and self.fault != "user_pause_keeps_owed":
                self.intent = "user_paused"
            return
        if not paused:
            self.finished = False
        self.intent = "user_paused" if paused else "playing"
        if paused and self.fault == "pause_hides_loss" and self.output == "lost":
            self.output = "running"
        self._pause_changed(paused)
        self._save()

    def _pause_changed(self, paused):
        self.faded = False
        if paused or self.phase() == "paused":
            self.supply = "paused"
        if not paused and self.stream == "asleep":
            if "resume_failed" in self.faults and self.fault != "resume_stays_asleep":
                self._reopen()
            elif "resume_failed" not in self.faults:
                self.stream = self.output = "running"

    def _next(self):
        if self.phase() in ("idle", "failed", "disconnected"):
            return "discarded"
        if self.audition is not None:
            raise Refused("audition in progress")
        if self.pending or self.in_flight:
            return "ignored"
        if self.finished:
            return "discarded"
        self.pending = True
        return "sent" if self._dispatch() else "waiting"

    def _dispatch(self):
        ready = self.prepared and self.changing_to is None and (self.paused or not self.analysis_busy)
        if not self.pending or not ready or (self.paused and not self.faded):
            return False
        self.pending = False
        if self.paused:
            self._change_item()
            self._poll()
            if self.fault == "next_resumes":
                self._set_paused(False)
        else:
            self.in_flight = True
        return True

    def _start_audition(self, action):
        if action == "audition_again" and not self.has_pair:
            raise Refused("no audition pair")
        if self.supply == "idle":
            self._start(cold=True)
        if self.supply == "failed":
            raise Refused("not playing")
        if "media_files" in self.faults:
            raise Refused("cannot read the pair")
        if "audition_prepare" in self.faults:
            self.audition_preparing = True
            self.intent = "user_paused" if self.paused else self.intent
            return
        self.audition_preparing = False
        self.audition = {"frames": 0, "item": self.item, "index": 0, "changing": False}
        self.has_pair = True
        if self.stream == "asleep":
            self.stream = self.output = "running"

    def _resume_autodj(self):
        if self.audition is None:
            raise Refused("no audition")
        self.audition = None
        if self.fault != "resume_keeps_pause":
            self.intent = "playing"
            self._pause_changed(False)
        self._save()

    # Engine and audio

    def _prepare(self):
        if "execution" not in self.faults and not self.prepared:
            self.prepared = True
            self.prepared_source = self.next_source

    def _change_item(self):
        self.index += 2 if self.fault == "next_twice" else 1
        self.current_source = (
            self.prepared_source if self.fault == "stale_prepared" else self.next_source
        )
        self.in_progress = self.changing_to = None
        self.started = self.prepared = self.in_flight = self.pending = False

    def _report(self, item):
        """Show the item. A lost event only costs the count: the engine still knows the item."""
        if "overflow" in self.faults:
            self.dropped += self.fault != "drop_not_counted"
            if self.fault == "overflow_stale":
                return
        self.item = item
        self.in_progress = None
        self.plays += 1
        self._save()

    def _poll(self):
        self.polls += 1
        if not self.started:
            self.started = True
            self._report(f"{self.current_source}-{self.index}")
        self._prepare()

    def _audio_pull(self, frames):
        if self.stream != "running":
            raise Refused("output not running")
        self.quiet_ms = 0
        if self.error == "until_callback":
            self.error = None
        if "render_lock_miss" in self.faults:
            self.silent = self.fault != "miss_audible"
            self.misses += self.fault != "miss_not_counted"
            self.missed_frames += frames
            if self.fault == "miss_recovers":
                self.output = "running"
            return
        self.output = "running"
        if self.audition is not None:
            self.audition["frames"] += frames
            self.audition["item"] = f"audition-{self.audition['index']}"
            self.polls += self.fault == "main_not_frozen"
        elif self.paused:
            self.faded = self.silent = True
            self.supply = "paused"
            self._dispatch()
            return
        else:
            if self.in_flight:
                self._change_item()
            self.frames += frames
            self._poll()
            self._dispatch()
        self.silent = "stall" in self.faults
        self.supply = "stalled" if self.silent else "ready"

    def _engine_event(self, event):
        if self.stream is None:
            raise Refused("no stream")
        if self.audition is not None:
            if event == "transition_ended":
                self.audition["index"] += 1
                self.audition["item"] = f"audition-{self.audition['index']}"
            return
        if self.finished:
            raise Refused("engine already ended")
        if event == "transition":
            if self.changing_to is not None:
                raise Refused("transition in progress")
            self.changing_to = self.next_source
            to = f"{self.next_source}-{self.index + 1}"
            self.in_progress = [f"{self.current_source}-{self.index}", to]
        elif event == "transition_ended":
            if self.changing_to is None:
                raise Refused("no transition")
            source = self.changing_to
            self._change_item()
            self.current_source = source
            self.started = True
            self._report(f"{source}-{self.index}")
        else:
            self.finished = self.faded = self.silent = True
            self.intent, self.supply = "ended", "paused"
            self.pending = self.in_flight = self.prepared = False

    def _audio_sleep(self):
        ready = self.faded or self.fault == "sleep_before_fade"
        auditioning = self.audition is not None and self.fault != "sleep_during_audition"
        preparing = self.audition_preparing and self.fault != "sleep_during_prepare"
        paused = self.paused or (self.fault == "sleep_during_audition" and self.audition is not None)
        if not paused or not ready or auditioning or preparing:
            raise Refused("fade not silent")
        if self.stream is None:
            raise Refused("no stream")
        self.stream, self.output = "asleep", "suspended_paused"
        if self.error and self.fault != "dormant_error_waits":
            self._reopen()

    def _audio_error(self, error):
        if error in HARMLESS_ERRORS or self.stream is None:
            return
        if self.error != "until_reopen":
            self.error = "until_reopen" if error == "stream_invalidated" else "until_callback"
        if self.stream == "asleep" and self.fault != "dormant_error_waits":
            self._reopen()

    def _reopen(self):
        """The output shows as lost only when this fails, until a callback proves it works."""
        self.faded = False
        if "open" in self.faults or self.fault == "never_reopens":
            self.stream, self.output = None, "lost"
            self.retry_at = self.now_ms + REOPEN_COOLDOWN_MS
            return
        self.stream, self.error, self.quiet_ms = "running", None, 0
        if self.output != "lost":
            self.output = "reopening"

    def _advance(self, ms):
        self.now_ms += ms
        if self.stream == "running":
            self.quiet_ms += ms
            if self.quiet_ms >= (1000 if self.error else STUCK_MS):
                self._reopen()
        elif self.stream is None and self.output == "lost" and self.now_ms >= self.retry_at:
            self._reopen()
        if self.save_failed and self.fault != "no_progress_retry":
            self._save()

    # The other ports

    def _media_session(self, event):
        intrusions = ("interruption_began", "focus_lost_permanently", "output_became_noisy")
        owed = self.intent == "interrupted_paused"
        if self.audition is not None:
            if event in intrusions and self.fault != "audition_ignores_call":
                self.audition = None
                self.intent = "user_paused"
                self._pause_changed(True)
                self._save()
            return
        before = self.paused
        if event == "interruption_began" and self.intent == "playing":
            self.intent = "interrupted_paused"
        elif event == "interruption_ended" and owed:
            self.intent = "playing"
        elif event in ("observation_lost", "observation_failed") and owed:
            if self.fault != "lost_keeps_owed":
                self.intent = "user_paused"
        elif event == "focus_lost_permanently" and self.intent != "ended":
            self.intent = "user_paused"
        elif event == "output_became_noisy" and (self.intent == "playing" or owed):
            if not owed or self.fault != "noisy_keeps_owed":
                self.intent = "user_paused"
        if self.paused != before:
            self.faded = False
            if not self.paused and self.stream == "asleep":
                if "resume_failed" in self.faults and self.fault != "resume_stays_asleep":
                    self._reopen()
                elif "resume_failed" not in self.faults:
                    self.stream = self.output = "running"
            self._save()

    def _switch_source(self, source):
        if "persistence" in self.faults and self.fault != "switch_on_failure":
            raise Refused("save failed")
        self.source = self.next_source = source
        if self.supply == "idle":
            self.current_source = source
        if self.fault not in ("switch_on_failure", "switch_unsaved"):
            self._save()
        self.in_flight = False
        if self.fault != "stale_prepared":
            self.prepared = False
        if self.supply != "idle":
            self._prepare()

    def _labeling_mode(self, enabled):
        if "persistence" in self.faults:
            if self.fault == "failed_mode_shown":
                self.labeling = enabled
            raise Refused("save failed")
        self.labeling = enabled
        if self.fault == "mode_applies_at_once" and self.active_labeling is not None:
            self.active_labeling = enabled
        self._save()

    def _save(self):
        """Progress never blocks the sound: a failed save is shown and the next one retries."""
        self.save_failed = "persistence" in self.faults
        if not self.save_failed and self.fault != "switch_unsaved":
            self.store.write_text(json.dumps(
                [self.source, self.plays, self.labeling and self.fault != "mode_not_saved"]), encoding="utf-8")

    def _fault(self, port, enabled):
        (self.faults.add if enabled else self.faults.discard)(port)
        if port == "execution" and not enabled and self.supply not in ("idle", "failed"):
            self._prepare()
        if port == "audition_prepare" and not enabled and self.audition_preparing:
            self.audition_preparing = False
            self.audition = {"frames": 0, "item": self.item, "index": 0, "changing": False}
            self.has_pair = True
            if self.stream == "asleep":
                self.stream = self.output = "running"

    def _observe(self):
        return "snapshot"

    def _crash_restart(self):
        self._boot()
        return "crashed"

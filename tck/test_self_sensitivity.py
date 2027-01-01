"""The TCK accepts a conforming SUT and rejects every deliberately broken one."""

import contextlib
import io
import json
import os
import shlex
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True

import dst
import runner
from conformance import Case, ConformanceFailure, control_driver
from fake_now_playing import NOW_PLAYING_FAULTS
from fake_player import FAULTS, LABELING_FAULTS
from fake_sut import OPTIONAL_CAPABILITIES
from fake_feedback import FEEDBACK_FAULTS
from fake_tags import TAG_FAULTS
from fake_import import IMPORT_FAULTS
from json_schema import ValidationError
from sut import WIRE

FAKE_SUT = Path(__file__).with_name("fake_sut.py")
ENTRY = {
    "req_id": "FP-PLAT-003",
    "test_id": "wire.unsupported_version",
    "issue": 1,
    "removal_condition": "the SUT refuses an unsupported version",
    "reason": "self-check",
}


ALL_CASES = runner.CASES
# The rule that each control test must see broken. fake_player.py describes the faults.
CONTROL_FAULTS = {
    "control.library_scan": ("false_baseline",),
    "control.library_edits": ("stale_row",),
    "control.library_analysis": ("retry_loop", "purge_manual"),
    "control.phase": ("stall_hidden", "pause_hides_loss", "open_failure_hidden"),
    "control.transport": ("toggle_ignored",),
    "control.next": ("next_twice",),
    "control.next_paused": ("next_resumes",),
    "control.next_without_output": ("open_failure_hidden",),
    "control.audition": ("main_not_frozen",),
    "control.resume_autodj": ("resume_keeps_pause",),
    "control.source_switch": ("switch_on_failure", "switch_unsaved", "stale_prepared"),
    "control.interruption": ("user_pause_keeps_owed", "lost_keeps_owed"),
    "control.output_recovery": ("never_reopens",),
    "control.stream_sleep": ("sleep_before_fade", "sleep_shown", "sleep_during_audition",
                             "sleep_during_prepare"),
    "control.resume_failed": ("resume_stays_asleep",),
    "control.lock_miss": ("miss_not_counted", "miss_audible"),
    "control.lock_miss_reopen": ("miss_recovers",),
    "control.progress_retry": ("no_progress_retry",),
    "control.overflow": ("drop_not_counted",),
    "control.audition_interruption": ("audition_ignores_call",),
    "control.noisy_interruption": ("noisy_keeps_owed",),
    "control.dormant_error": ("dormant_error_waits",),
    "control.overflow_state": ("overflow_stale",),
}
HISTORY_FAULTS = {
    "history.heard": ("heard_on_audition", "heard_names_previous_item"),
    "history.saturation": ("saturation_overflows",),
    "history.remove_duplicate": ("duplicate_remove_rewrites",),
    "history.clear_arrivals": ("arrivals_resurrect", "clear_log_clears_counts",
                               "clear_counts_clears_log"),
    "history.truncated_append": ("truncated_append_corrupts",),
    "history.compact_unreadable": ("compact_drops_unreadable",),
    "history.partial_save": ("revision_stuck_on_partial",),
    "history.contend": ("busy_destroys_original", "unlocked_clear_log", "unlocked_clear_counts",
                        "unlocked_clear_track", "unlocked_remove", "unlocked_compact",
                        "unlocked_heard"),
}
# The rule that each tags test must see broken. fake_tags.py describes the faults.
TAGS_TEST_FAULTS = {
    "tags.identity": ("case_splits_tags", "nfc_skipped", "long_name_accepted", "number_is_year"),
    "tags.automatic_year": ("lower_rank_hides_problem", "original_year_used", "future_year_used",
                            "outdated_metadata_used"),
    "tags.effective": ("embedded_spelling_wins", "add_keeps_removal", "limit_ignores_embedded"),
    "tags.batch": ("partial_batch", "copies_differ", "no_op_saves", "replaced_file_edited",
                   "music_written"),
    "tags.concurrent": ("stale_overwrites", "lock_ignored"),
    "tags.save_failure": ("failed_save_shown",),
    "tags.migration": ("load_converts_file", "backup_missing", "backup_overwritten"),
    "tags.unreadable": ("damaged_replaced", "damaged_hides_embedded"),
}
FEEDBACK_TEST_FAULTS = {
    "feedback.allowlist": ("includes_labels",),
    "feedback.missing": ("missing_as_corrupt",),
    "feedback.corrupt": ("corrupt_as_empty",),
    "feedback.unknown_flags": ("unknown_flag_accepted",),
    "feedback.write_failure": ("partial_dest_left",),
}

# The rule that each test of the two small capabilities must see broken. fake_now_playing.py and
# fake_player.py describe the faults.
SMALL_TEST_FAULTS = {
    "now_playing.projection": ("audition_title_shown", "pause_hides_title", "paused_is_playing",
                               "incoming_title_shown"),
    "now_playing.metadata": ("blank_title_shown", "spaces_kept", "missing_artist_named"),
    "now_playing.port": ("invalid_port_replaced", "zero_listens", "listens_everywhere"),
    "now_playing.requests": ("path_before_host", "method_before_host", "origin_accepted",
                             "any_host_accepted", "first_host_wins", "large_request_accepted",
                             "bad_text_accepted", "old_http_accepted"),
    "labeling.start": ("labels_full_tracks", "labeling_drops_history", "labeling_shows_wait"),
    "labeling.change": ("mode_applies_at_once", "mode_change_hidden", "mode_not_saved",
                        "failed_mode_shown"),
}

IMPORT_TEST_FAULTS = {
    "import.same_name": ("skip_collision_number", "dedup_same_content"),
    "import.no_overwrite": ("overwrite_existing",),
    "import.unsupported": ("import_unsupported",),
    "import.sanitize": ("keep_malicious_name",),
    "import.part_in_flight": ("delete_live_part",),
    "import.part_idle": ("keep_idle_part",),
    "import.legacy": ("ignore_legacy",),
    "import.read_dir_fail": ("destroy_on_read_fail",),
}


def command_line(*arguments):
    quote = (lambda text: f'"{text}"') if os.name == "nt" else shlex.quote
    return " ".join(quote(str(argument)) for argument in arguments)


class SelfSensitivityTest(unittest.TestCase):
    def setUp(self):
        # These tests have their own checks below, so the others need not repeat them.
        own = (CONTROL_FAULTS.keys() | TAGS_TEST_FAULTS.keys() | HISTORY_FAULTS.keys()
               | FEEDBACK_TEST_FAULTS.keys() | SMALL_TEST_FAULTS.keys()
               | IMPORT_TEST_FAULTS.keys())
        others = [case for case in ALL_CASES if case.test_id not in own]
        cases = mock.patch.object(runner, "CASES", others)
        cases.start()
        self.addCleanup(cases.stop)
        # The space proves that --sut keeps a quoted path together.
        directory = tempfile.TemporaryDirectory(prefix="tck self check ")
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)
        self.checkout = self.directory / "checkout"
        self.checkout.mkdir()
        self.git("init", "-q")
        with open(self.checkout / ".git" / "config", "a", encoding="utf-8") as config:
            config.write(
                "[user]\nname = TCK self-check\nemail = tck@example.invalid\n"
                "[commit]\ngpgsign = false\n[core]\nhooksPath = no-hooks\n"
            )
        (self.checkout / ".gitignore").write_text("ignored.txt\n", encoding="utf-8")
        for name in ("tracked.txt", "dirty.txt"):
            (self.checkout / name).write_text("committed\n", encoding="utf-8")
        self.git("add", ".")
        self.git("commit", "-qm", "fixture")
        # A run is legitimate in a checkout with edits; only further changes are not.
        (self.checkout / "dirty.txt").write_text("edited before the run\n", encoding="utf-8")

    def git(self, *arguments):
        subprocess.run(
            ["git", "-C", str(self.checkout), *arguments],
            check=True, capture_output=True, stdin=subprocess.DEVNULL,
        )

    def run_command(self, command, entries=(), timeout=30):
        ledger = self.directory / "xfail.json"
        ledger.write_text(json.dumps({"entries": list(entries)}), encoding="utf-8")
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            status = runner.main([
                "--sut", command, "--xfail", str(ledger),
                "--repo-root", str(self.checkout), "--timeout", str(timeout),
            ])
        return status, output.getvalue()

    def run_fake(self, fault, *arguments, **options):
        command = command_line(sys.executable, "-B", FAKE_SUT, fault, *arguments)
        return self.run_command(command, **options)

    def assert_rejected(self, fault, *expected, arguments=(), **options):
        with self.subTest(fault=fault):
            status, output = self.run_fake(fault, *arguments, **options)
            self.assertEqual(status, 1, output)
            for text in expected:
                self.assertIn(text, output)

    def test_conforming_sut_passes(self):
        for behavior, cases in (("none", ALL_CASES), ("sends_event", runner.CASES)):
            with self.subTest(behavior=behavior), mock.patch.object(runner, "CASES", cases):
                status, output = self.run_fake(behavior)
                self.assertEqual(status, 0, output)
                self.assertEqual(output.count("PASS "), len(runner.CASES), output)

    def test_undeclared_optional_capability_skips_only_its_tests(self):
        self.assertEqual(
            OPTIONAL_CAPABILITIES, WIRE.document["$defs"]["optional_capability"]["enum"])
        # The body makes its own handshake, as the tests of a required capability do.
        cases = tuple(Case(f"optional.{name}", "FP-UI-001", control_driver, capability=name)
                      for name in OPTIONAL_CAPABILITIES)
        for behavior, outcome in (("required_only", "SKIP"), ("declares_optional", "PASS")):
            with self.subTest(behavior=behavior), \
                    mock.patch.object(runner, "CASES", (*runner.CASES, *cases)):
                status, output = self.run_fake(behavior)
                self.assertEqual(status, 0, output)
                skipped = 0
                for case in cases:
                    expected = outcome
                    self.assertIn(f"{expected} {case.test_id} [FP-UI-001]", output)
                    reason = f"the SUT does not declare {case.capability}"
                    self.assertEqual(reason in output, expected == "SKIP", output)
                    skipped += expected == "SKIP"
                self.assertEqual(output.count("SKIP "), skipped, output)

    def test_capability_gate_hides_no_failure(self):
        def fail(sut):
            raise ConformanceFailure("broken feature")

        with self.assertRaises(ValidationError):
            Case("optional.typo", "FP-UI-001", fail, capability="tag")
        case = Case("optional.tags", "FP-UI-001", fail, capability="tags")
        for fault, outcome, *arguments in (
            ("declares_optional", "FAIL"), ("undeclared_handshake", "FAIL"), ("crashes", "FAIL"),
            ("changes_file", "NOT ISOLATED", str(self.checkout)),
        ):
            with self.subTest(fault=fault):
                argv = [sys.executable, "-B", str(FAKE_SUT.resolve()), fault, *arguments]
                result = runner.run_case(case, argv, runner.Checkout(self.checkout), 30, None)
                self.assertEqual(result[:2], (False, outcome), result[2])

    def test_broken_persistence_fails(self):
        faults = {
            "progress": ("consume_passive", "consume_reserve", "ignore_conflict", "replace_identity"),
            "migration": ("break_migration",), "conflict": ("break_choose_queue",),
            "corruption": ("break_malformed", "wrong_legacy_scope"),
            "interruption": ("break_save_partial",),
            "lock": ("break_lock",), "maps": ("break_maps",),
            "feedback": ("break_feedback",), "session": ("break_session",),
        }
        for name, mutations in faults.items():
            case = next(c for c in runner.CASES if c.test_id == "persistence." + name)
            for fault in mutations:
                with self.subTest(fault=fault):
                    argv = [sys.executable, "-B", str(FAKE_SUT.resolve()), fault]
                    accepted, outcome, detail = runner.run_case(case, argv, runner.Checkout(self.checkout), 30, None)
                    self.assertFalse(accepted)
                    self.assertEqual(outcome, "FAIL", detail)
                    self.assertIn("yielded", detail)

    def test_broken_control_trace_fails(self):
        for fault in ("main_not_frozen", "repeat_seq", "missing_trace", "dropped_trace", "invalid_trace"):
            self.assert_rejected(fault, "FAIL control.trace")

    def run_case(self, test_id, fault, expected=None):
        case = next(case for case in ALL_CASES if case.test_id == test_id)
        argv = [sys.executable, "-B", str(FAKE_SUT.resolve()), fault]
        return runner.run_case(case, argv, runner.Checkout(self.checkout), 30, expected)

    def test_broken_control_fails(self):
        for test_id, faults in CONTROL_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_every_control_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES if case.test_id.startswith("control.")}
        self.assertEqual(tests - {"control.trace"}, CONTROL_FAULTS.keys())
        used = {fault for faults in CONTROL_FAULTS.values() for fault in faults}
        history = {fault for faults in HISTORY_FAULTS.values() for fault in faults}
        self.assertEqual(FAULTS.keys(), used | history)

    def test_broken_history_fails(self):
        for test_id, faults in HISTORY_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_every_history_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES if case.test_id.startswith("history.")}
        self.assertEqual(tests, HISTORY_FAULTS.keys())

    def test_broken_tags_fail(self):
        for test_id, faults in TAGS_TEST_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_every_tags_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES if case.capability == "tags"}
        self.assertEqual(tests, TAGS_TEST_FAULTS.keys())
        used = {fault for faults in TAGS_TEST_FAULTS.values() for fault in faults}
        self.assertEqual(TAG_FAULTS.keys(), used)

    def test_broken_feedback_fails(self):
        for test_id, faults in FEEDBACK_TEST_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_broken_now_playing_and_labeling_fail(self):
        for test_id, faults in SMALL_TEST_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_every_now_playing_and_labeling_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES
                 if case.capability in ("now_playing", "labeling")}
        self.assertEqual(tests, SMALL_TEST_FAULTS.keys())
        used = {fault for faults in SMALL_TEST_FAULTS.values() for fault in faults}
        self.assertEqual(NOW_PLAYING_FAULTS.keys() | LABELING_FAULTS.keys(), used)

    def test_every_feedback_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES if case.capability == "feedback"}
        self.assertEqual(tests, FEEDBACK_TEST_FAULTS.keys())
        used = {fault for faults in FEEDBACK_TEST_FAULTS.values() for fault in faults}
        self.assertEqual(FEEDBACK_FAULTS.keys(), used)

    def test_broken_import_fails(self):
        for test_id, faults in IMPORT_TEST_FAULTS.items():
            for fault in faults:
                with self.subTest(test_id=test_id, fault=fault):
                    accepted, outcome, detail = self.run_case(test_id, fault)
                    self.assertEqual((accepted, outcome), (False, "FAIL"), detail)

    def test_every_import_test_and_fault_is_covered(self):
        tests = {case.test_id for case in ALL_CASES if case.capability == "import"}
        self.assertEqual(tests, IMPORT_TEST_FAULTS.keys())
        used = {fault for faults in IMPORT_TEST_FAULTS.values() for fault in faults}
        self.assertEqual(IMPORT_FAULTS.keys(), used)

    def simulate(self, fault, *arguments):
        command = command_line(sys.executable, "-B", FAKE_SUT, fault)
        ledger = self.directory / "empty.json"
        ledger.write_text('{"entries": []}', encoding="utf-8")
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            status = runner.main([
                "--sut", command, "--xfail", str(ledger), "--repo-root", str(self.checkout),
                "--dst-artifacts", str(self.directory / "artifacts"), *arguments,
            ])
        return status, output.getvalue()

    def test_simulation_accepts_a_conforming_player(self):
        status, output = self.simulate("none", "--dst-seeds")
        self.assertEqual(status, 0, output)
        self.assertEqual(output.count("PASS "), len(dst.fixed_seeds()), output)
        status, output = self.simulate("none", "--dst-explore", "6")
        self.assertEqual((status, output.count("PASS ")), (0, 6), output)

    def test_simulation_rejects_broken_players(self):
        found = {
            ("playback", 1): ("next_twice", "stale_prepared"),
            ("playback", 8): ("next_resumes", "switch_on_failure", "switch_unsaved"),
            ("playback", 11): ("miss_not_counted", "miss_audible"),
            ("playback", 26): ("sleep_before_fade",),
            ("playback", 37): ("open_failure_hidden",),
            ("audition", 4): ("resume_keeps_pause", "main_not_frozen", "audition_title_shown"),
            ("stream_sleep", 113): ("sleep_shown",),
            ("history", 3): ("clear_counts_clears_log",),
            ("history", 7): ("revision_stuck_on_partial", "heard_on_audition",
                             "clear_log_clears_counts", "busy_destroys_original"),
        }
        self.assertLessEqual(found.keys(), set(dst.fixed_seeds()))
        for (profile, seed), faults in found.items():
            for fault in faults:
                with self.subTest(fault=fault):
                    status, output = self.simulate(
                        fault, "--dst-profile", profile, "--dst-seeds", str(seed))
                    self.assertEqual(status, 1, output)
                    self.assertIn(f"FAIL dst.{profile} seed {seed}", output)

    def test_simulation_rejects_every_broken_import_rule(self):
        fixed = [str(seed) for profile, seed in dst.fixed_seeds() if profile == "import"]
        for fault in IMPORT_FAULTS:
            with self.subTest(fault=fault):
                status, output = self.simulate(
                    fault, "--dst-profile", "import", "--dst-seeds", *fixed)
                self.assertEqual(status, 1, output)
                self.assertIn("FAIL dst.import", output)
                self.assertIn("FP-DATA-02", output)

    def test_simulation_rejects_every_broken_tag_rule(self):
        fixed = [str(seed) for profile, seed in dst.fixed_seeds() if profile == "tags"]
        for fault in TAG_FAULTS:
            with self.subTest(fault=fault):
                status, output = self.simulate(
                    fault, "--dst-profile", "tags", "--dst-seeds", *fixed)
                self.assertEqual(status, 1, output)
                self.assertIn("FAIL dst.tags", output)
                self.assertIn("FP-DATA-01", output)

    def test_simulation_skips_an_undeclared_capability(self):
        status, output = self.simulate("required_only", "--dst-profile", "tags", "--dst-seeds")
        self.assertEqual((status, output.count("SKIP dst.tags"), output.count("PASS ")),
                         (0, 3, 0), output)

    def test_simulation_failure_can_be_reproduced(self):
        arguments = ("--dst-profile", "playback", "--dst-seeds", "1")
        target = self.directory / "artifacts" / "playback-1"
        names = ("failure.json", "commands.ndjson", "trace.ndjson")
        runs = []
        for _ in range(2):
            self.simulate("stale_prepared", *arguments)
            runs.append([(target / name).read_text(encoding="utf-8") for name in names])
        self.assertEqual(runs[0], runs[1])
        failure = json.loads(runs[0][0])
        self.assertEqual((failure["seed"], failure["profile"]), (1, "playback"))
        self.assertIn("FP-ORCH-008", failure["error"])
        commands = [json.loads(line) for line in runs[0][1].splitlines()]
        traces = [json.loads(line) for line in runs[0][2].splitlines()]
        self.assertEqual([trace["data"]["command"] for trace in traces], commands)

    def test_broken_audio_fails(self):
        self.assert_rejected("no_seal", "FAIL audio.seal")
        self.assert_rejected("reset_fade", "FAIL audio.render")
        self.assert_rejected("lost_miss", "FAIL audio.early_return")
        self.assert_rejected("unsafe_return", "FAIL audio.early_return")

    def test_broken_handshake_fails(self):
        self.assert_rejected("wrong_wire_version", "FAIL wire.handshake", "invalid message")
        self.assert_rejected("boolean_wire_version", "FAIL wire.handshake", "invalid message")
        self.assert_rejected("wrong_edition", "FAIL wire.handshake", "spec_edition is 2.0.0")
        self.assert_rejected("undeclared_handshake", "FAIL wire.handshake", "invalid message")
        self.assert_rejected("wrong_id", "FAIL wire.handshake", "has id 'another'")
        self.assert_rejected("undocumented_member", "FAIL wire.handshake", "invalid message")

    def test_unsupported_version_must_be_refused(self):
        self.assert_rejected("accepts_any_version", "FAIL wire.unsupported_version")
        self.assert_rejected("wrong_error_code", "FAIL wire.unsupported_version", "invalid_request")

    def test_malformed_output_fails(self):
        self.assert_rejected("malformed_json", "FAIL wire.handshake", "invalid message")
        self.assert_rejected("logs_to_stdout", "FAIL wire.handshake", "invalid message")

    def test_crash_and_silence_fail(self):
        self.assert_rejected("crashes", "FAIL wire.handshake", "fake crash report")
        self.assert_rejected("never_answers", "FAIL wire.handshake", "no answer in 1 s", timeout=1)

    def test_unclean_shutdown_fails(self):
        self.assert_rejected("talks_after_shutdown", "FAIL wire.shutdown", "output after shutdown")
        self.assert_rejected("wrong_exit_status", "FAIL wire.shutdown", "exit status 3")
        self.assert_rejected("ignores_shutdown", "FAIL wire.shutdown", timeout=3)

    def test_each_run_gets_a_new_directory_and_removes_it(self):
        record = self.directory / "workdirs.txt"
        status, output = self.run_fake("records_workdir", record)
        self.assertEqual(status, 0, output)
        workdirs = record.read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(set(workdirs)), len(runner.CASES))
        for workdir in workdirs:
            self.assertFalse(Path(workdir).exists(), workdir)

    def test_checkout_change_fails(self):
        for fault in ("adds_file", "adds_ignored_file", "changes_file", "changes_dirty_file",
                      "stages_file", "commits_file"):
            self.assert_rejected(fault, "NOT ISOLATED", arguments=[self.checkout])

    def test_xfail_does_not_cover_a_checkout_change(self):
        entries = [{**ENTRY, "test_id": case.test_id, "req_id": case.req_id} for case in runner.CASES]
        self.assert_rejected(
            "changes_file", "NOT ISOLATED", arguments=[self.checkout], entries=entries
        )

    def test_listed_failure_is_expected(self):
        status, output = self.run_fake("accepts_any_version", entries=[ENTRY])
        self.assertEqual(status, 0, output)
        self.assertIn("XFAIL wire.unsupported_version", output)

    def test_listed_failure_covers_no_other_test(self):
        self.assert_rejected("wrong_edition", "FAIL wire.handshake", entries=[ENTRY])

    def test_xpass_fails(self):
        self.assert_rejected("none", "XPASS wire.unsupported_version", entries=[ENTRY])

    def test_invalid_ledger_stops_the_run(self):
        invalid = {
            "no requirement ID": [{k: v for k, v in ENTRY.items() if k != "req_id"}],
            "malformed requirement ID": [{**ENTRY, "req_id": "PLAT-3"}],
            "requirement of another test": [{**ENTRY, "req_id": "FP-PLAT-001"}],
            "no Issue": [{k: v for k, v in ENTRY.items() if k != "issue"}],
            "blank removal condition": [{**ENTRY, "removal_condition": " "}],
            "unknown test": [{**ENTRY, "test_id": "wire.unknown"}],
            "repeated test": [ENTRY, ENTRY],
        }
        for problem, entries in invalid.items():
            with self.subTest(problem=problem):
                status, output = self.run_fake("none", entries=entries)
                self.assertEqual(status, 2, output)

    def test_missing_program_stops_the_run(self):
        entries = [{**ENTRY, "test_id": case.test_id, "req_id": case.req_id} for case in runner.CASES]
        missing = self.directory / "no-such-program"
        status, output = self.run_command(command_line(missing), entries=entries)
        self.assertEqual(status, 2, output)


if __name__ == "__main__":
    unittest.main()

"""The converter refuses traces that prove nothing. trace_validation.py --self-check runs TLC."""

import copy
import re
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

import dst
import tlc
import trace_validation
from conformance import CASES
from sut import Checkout

HERE = Path(__file__).resolve().parent


class TraceValidationTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        argv = [sys.executable, "-B", str(HERE / "fake_sut.py"), "none"]
        scenario = trace_validation.MODELS["TransportPhase"].scenarios["phases"]
        cls.trace = trace_validation.record(argv, Checkout(HERE.parent), 30, "phases", scenario)

    def assert_refused(self, change, message):
        trace = copy.deepcopy(self.trace)
        change(trace)
        with self.assertRaisesRegex(trace_validation.Unusable, message):
            trace_validation.convert("TransportPhase", trace)

    def test_every_event_is_converted(self):
        records = trace_validation.convert("TransportPhase", self.trace)
        self.assertEqual(len(records), len(self.trace))
        self.assertEqual([record["op"] for record in records[:3]], ["start", "audio_pull", "toggle"])
        self.assertEqual(records[1]["phase"], "playing")
        self.assertTrue(records[1]["mainMoved"])

    def test_unusable_traces_are_refused(self):
        self.assert_refused(lambda trace: trace.clear(), "empty")
        self.assert_refused(lambda trace: trace.pop(1), "event 2 is missing")
        self.assert_refused(lambda trace: trace[1].update(run_id="other"), "another run")
        self.assert_refused(lambda trace: trace[1]["data"].update(dropped=1), "lost event")
        self.assert_refused(lambda trace: trace[1]["data"].pop("snapshot"), "incomplete")
        self.assert_refused(
            lambda trace: trace[1]["data"].update(command={"kind": "crash_restart"}),
            "does not describe crash_restart")

    def test_models_match_their_profiles_and_tests(self):
        tests = {case.test_id for case in CASES}
        for name, model in trace_validation.MODELS.items():
            with self.subTest(model=name):
                trace_validation._configuration(name, "NotAccepted", **dict(model.constants))
                self.assertLessEqual({test_id for test_id, _ in model.defects}, tests)
                named = {scenario for _, scenario in (*model.defects, *model.faults)}
                self.assertLessEqual(named, model.scenarios.keys())
                used = {
                    trace_validation._operation(command)
                    for _, commands, _ in dst.PROFILES.get(model.directory, ())
                    for command in commands
                }
                self.assertLessEqual(used, model.vocabulary | trace_validation.NEUTRAL)

    def test_both_tlc_pins_agree(self):
        checker = (HERE.parent / "verification/check_source_switch.py").read_text(encoding="utf-8")
        pins = re.findall(r'(?m)^TLC_(?:SHA256|URL) = "(.+)"$', checker)
        self.assertEqual(pins, [tlc.SHA256, tlc.URL])


if __name__ == "__main__":
    unittest.main()

import importlib.util
from pathlib import Path
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location(
    "transport_phase_check", Path(__file__).with_name("check_transport_phase.py")
)
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)

SOURCE = """fn record_pause_change(paused: &AtomicBool, now_paused: bool) {
    if now_paused && get_phase() != Phase::Disconnected {
        set_phase(Phase::Paused);
    }
}

fn other() {
    let x = 1;
}

#[cfg(test)]
mod tests {
    fn helper() {
        set_phase(Phase::Idle);
    }
}
"""


class TransportPhaseSourceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.tree = Path(self.temp.name)
        self.model = self.tree / CHECK.SPEC
        self.model.parent.mkdir(parents=True)
        self.source = self.tree / CHECK.SOURCE
        self.source.parent.mkdir(parents=True)
        self.source.write_text(SOURCE)
        core = self.tree / CHECK.CORE
        core.parent.mkdir(parents=True)
        core.write_text("fn update(&self) {\n    self.axes.update(order, order, change);\n}\n")
        self.model.write_text(
            "Write ==\n"
            "    /\\ phase' = \"paused\"  \\* lib.rs:record_pause_change | set_phase(Phase::Paused);\n"
        )

    def test_current_model_validates_against_the_checkout(self):
        root = Path(__file__).resolve().parents[1]
        self.assertEqual(CHECK.validate_source_references(root), CHECK.SOURCE_REFERENCE_COUNT)
        self.assertEqual(CHECK.validate_phase_writers(root), CHECK.PHASE_WRITERS)

    def test_reference_survives_moved_lines(self):
        self.source.write_text("// inserted\n\n" + SOURCE)
        self.assertEqual(CHECK.validate_source_references(self.tree, expected_count=1), 1)

    def test_reference_survives_rewrapped_code(self):
        self.source.write_text(SOURCE.replace("set_phase(Phase::Paused);", "set_phase(\n            Phase::Paused,\n        );"))
        self.assertEqual(CHECK.validate_source_references(self.tree, expected_count=1), 1)
        self.assertEqual(CHECK.layout_free("initial_paused: bool,"), CHECK.layout_free("initial_paused: bool"))

    def test_fragment_outside_its_function_is_rejected(self):
        self.source.write_text(SOURCE.replace(
            "        set_phase(Phase::Paused);\n", "").replace("    let x = 1;\n", "    set_phase(Phase::Paused);\n"))
        with self.assertRaisesRegex(RuntimeError, r"TransportPhase.tla:2 expects fn record_pause_change"):
            CHECK.validate_source_references(self.tree, expected_count=1)

    def test_renamed_function_is_rejected(self):
        self.source.write_text(SOURCE.replace("fn record_pause_change", "fn record_pause"))
        with self.assertRaisesRegex(RuntimeError, r"no longer defines"):
            CHECK.validate_source_references(self.tree, expected_count=1)

    def test_writers_ignore_test_modules(self):
        self.assertEqual(
            CHECK.validate_phase_writers(self.tree, expected={"record_pause_change": 1}),
            {"record_pause_change": 1},
        )

    def test_new_writer_is_rejected(self):
        self.source.write_text(SOURCE.replace("    let x = 1;\n", "    set_phase(Phase::Playing);\n"))
        with self.assertRaisesRegex(RuntimeError, r"set_phase writers changed"):
            CHECK.validate_phase_writers(self.tree, expected={"record_pause_change": 1})

    def test_atomic_phase_write_counts_as_a_writer(self):
        self.source.write_text(SOURCE.replace(
            "    let x = 1;\n", "    let _ = self.axes.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |p| Some(p));\n"))
        with self.assertRaisesRegex(RuntimeError, r"set_phase writers changed"):
            CHECK.validate_phase_writers(self.tree, expected={"record_pause_change": 1})

    def test_every_atomic_write_method_counts_and_a_load_does_not(self):
        for call in ("try_update(Ordering::Relaxed, Ordering::Relaxed, |p| Some(p))",
                     "update(Ordering::Relaxed, Ordering::Relaxed, |p| p)",
                     "swap(0, Ordering::Relaxed)"):
            with self.subTest(call=call):
                self.source.write_text(SOURCE.replace("    let x = 1;\n", f"    let _ = self.axes.{call};\n"))
                with self.assertRaisesRegex(RuntimeError, r"set_phase writers changed"):
                    CHECK.validate_phase_writers(self.tree, expected={"record_pause_change": 1})
        self.source.write_text(SOURCE.replace("    let x = 1;\n", "    let x = self.axes.load(Ordering::Relaxed);\n"))
        CHECK.validate_phase_writers(self.tree, expected={"record_pause_change": 1})

    def test_config_keeps_only_the_named_rules(self):
        cfg = "SPECIFICATION Spec\nINVARIANTS\n  TypeOK\n  A\n  B\n"
        self.assertEqual(CHECK.config_for(cfg, ("B",)), "SPECIFICATION Spec\nINVARIANTS\n  TypeOK\n  B\n")


if __name__ == "__main__":
    unittest.main()

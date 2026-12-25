import importlib.util
from pathlib import Path
import shutil
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location(
    "audio_focus_check", Path(__file__).with_name("check_audio_focus.py")
)
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)
ROOT = Path(__file__).resolve().parents[1]


class AudioFocusSourceTests(unittest.TestCase):
    """Edit a copy of the real sources the way a regression would."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.tree = Path(self.temp.name)
        for name in (CHECK.KOTLIN, CHECK.RUST, CHECK.SPEC):
            (self.tree / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, self.tree / name)

    def edit(self, name, old, new):
        path = self.tree / name
        text = path.read_text(encoding="utf-8")
        self.assertEqual(text.count(old), 1, old)
        path.write_text(text.replace(old, new), encoding="utf-8")

    def test_current_model_validates_against_the_checkout(self):
        self.assertEqual(CHECK.validate_source_references(self.tree), CHECK.SOURCE_REFERENCE_COUNT)
        CHECK.validate_writers(self.tree)

    def test_app_button_without_the_cancel_is_rejected(self):
        self.edit(CHECK.RUST, "    service_listener_pressed();\n", "    service_sync_state();\n")
        with self.assertRaisesRegex(RuntimeError, r"expects toggle_pause to contain"):
            CHECK.validate_source_references(self.tree)

    def test_session_press_without_the_cancel_is_rejected(self):
        self.edit(CHECK.KOTLIN, "                svc.pausedForTransientFocus = false\n", "")
        with self.assertRaisesRegex(RuntimeError, r"expects setPausedFromSession to contain"):
            CHECK.validate_source_references(self.tree)
        with self.assertRaisesRegex(RuntimeError, r"writers changed"):
            CHECK.validate_writers(self.tree)

    def test_request_that_a_call_drops_is_rejected(self):
        self.edit(CHECK.KOTLIN, "            .setAcceptsDelayedFocusGain(true)\n", "")
        with self.assertRaisesRegex(RuntimeError, r"expects ensureAudioFocus to contain"):
            CHECK.validate_source_references(self.tree)

    def test_new_pause_path_is_rejected(self):
        self.edit(CHECK.KOTLIN, "    private fun syncInPlace() {\n",
                  "    private fun syncInPlace() {\n        onNativeControl(CONTROL_PAUSE)\n")
        with self.assertRaisesRegex(RuntimeError, r"pause callers changed"):
            CHECK.validate_writers(self.tree)

    def test_new_rust_pause_path_is_rejected(self):
        self.edit(CHECK.RUST, "fn skip_next() -> Result<(), String> {\n",
                  "fn skip_next() -> Result<(), String> {\n    flip_paused(&PAUSED);\n")
        with self.assertRaisesRegex(RuntimeError, r"set_paused callers changed"):
            CHECK.validate_writers(self.tree)

    def test_config_turns_off_only_the_named_cancel(self):
        cfg = CHECK.config_for((ROOT / CHECK.CONFIG).read_text(), "YourPauseStays", off="AppCancels")
        self.assertIn("AppCancels = FALSE\n  SessionCancels = TRUE\n", cfg)
        self.assertTrue(cfg.endswith("INVARIANTS\n  TypeOK\n  YourPauseStays\nCHECK_DEADLOCK FALSE\n"))


if __name__ == "__main__":
    unittest.main()

import ael.impl
import ael.ref

impl.Bind(ref.component("player_core")) {owns = [impl.glob("player-core/src/**")]}

impl.Bind(ref.requirement("FP-AUD-001")) {
    verified_by = [
        impl.file("verification/output_guard/check.py", purpose = "Runs the guard on every f32 value and checks that each device stream is wrapped in it.")
        impl.symbol("test_seal_bits", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-AUD-002")) {
    verified_by = [
        impl.symbol("test_render_envelopes", file = "tck/conformance.py")
        impl.file("tck/audio.json", purpose = "Binary32 vectors for both audio levels.")
    ]
}

impl.Bind(ref.requirement("FP-AUD-003")) {
    verified_by = [impl.symbol("test_early_return", file = "tck/conformance.py")]
    unverified = [impl.Gap {reason = "The headless pull detects lock waits but cannot detect file I/O or logging in a device adapter."}]
}

impl.Bind(ref.requirement("FP-AUD-004")) {
    verified_by = [
        impl.symbol("callback_progress_clears_only_recoverable_errors")
        impl.symbol("overflow_counts_every_dropped_event")
        impl.symbol("pause_right_after_resume_waits_for_the_callback_in_progress")
    ]
    unverified = [impl.Gap {reason = "The TCK cannot yet drive a physical output suspension and reopen."}]
}

impl.Bind(ref.requirement("FP-PLAT-002")) {
    verified_by = [impl.file("scripts/check-release-invariants.sh", purpose = "Checks the JNI names, distribution identity, minimum SDK, page alignment, context setup and import guards.")]
}

impl.Bind(ref.requirement("FP-DATA-001")) {
    verified_by = [
        impl.symbol("source_switch_persist_failure_aborts_the_real_fence_without_retargeting_future")
    ]
}

impl.Bind(ref.requirement("FP-DATA-002")) {
    verified_by = [
        impl.symbol("test_unsaved_session", file = "tck/conformance.py")
    ]
    unverified = [impl.Gap {reason = "Known failure tracked in Issue #292 and enforced by the TCK expected-failure ledger."}]
}

impl.Bind(ref.requirement("FP-DATA-003")) {
    verified_by = [
        impl.symbol("test_migration", file = "tck/conformance.py")
        impl.file("tck/persistence.json", purpose = "Legacy, corrupted and interrupted playback snapshots and expected observations.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-004")) {
    verified_by = [
        impl.symbol("test_conflict", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-005")) {
    verified_by = [
        impl.symbol("test_corruption", file = "tck/conformance.py")
    ]
    unverified = [impl.Gap {reason = "The app UI receives the recovery reason but does not yet display the affected file and supported generations from load_report."}]
}

impl.Bind(ref.requirement("FP-DATA-006")) {
    verified_by = [
        impl.symbol("test_corrupt_maps", file = "tck/conformance.py")
    ]
    unverified = [impl.Gap {reason = "Known failure tracked in Issue #292 and enforced by the TCK expected-failure ledger."}]
}

impl.Bind(ref.requirement("FP-DATA-007")) {
    verified_by = [
        impl.symbol("test_interruption", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-008")) {
    verified_by = [
        impl.symbol("test_exclusive_lock", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-009")) {
    verified_by = [
        impl.symbol("test_feedback", file = "tck/conformance.py")
    ]
    unverified = [impl.Gap {reason = "Known failure tracked in Issue #292 and enforced by the TCK expected-failure ledger."}]
}

impl.Bind(ref.requirement("FP-DATA-010")) {
    verified_by = [
        impl.symbol("reset_is_consumed_once_and_keeps_manual_edits")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-009")) {
    verified_by = [
        impl.symbol("test_progress", file = "tck/conformance.py")
        impl.file("tck/persistence_progress.json", purpose = "Decision vectors derived from the seven progress and recovery proof harnesses.")
        impl.symbol("supply_pop_preserves_unstarted_occurrence_across_restart")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-002")) {
    verified_by = [impl.symbol("test_control_trace", file = "tck/conformance.py")]
    unverified = [impl.Gap {reason = "The smoke test checks snapshots and trace order for one deterministic run. Concurrent interleavings and trace validation remain for W1-05."}]
}

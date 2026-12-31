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

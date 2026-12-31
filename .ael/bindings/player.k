import ael.impl
import ael.ref

impl.Bind(ref.component("player_core")) {owns = [impl.glob("player-core/src/**")]}

impl.Bind(ref.requirement("FP-AUD-001")) {
    verified_by = [impl.file("verification/output_guard/check.py", purpose = "Runs the guard on every f32 value and checks that each device stream is wrapped in it.")]
}

impl.Bind(ref.requirement("FP-PLAT-002")) {
    verified_by = [impl.file("scripts/check-release-invariants.sh", purpose = "Checks the JNI names, distribution identity, minimum SDK, page alignment, context setup and import guards.")]
}

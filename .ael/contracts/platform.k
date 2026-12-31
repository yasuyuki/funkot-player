import ael.impl
import ael.ref
import ext

ext.PermanentRequirement("FP-PLAT-001") {
    title = "Thin platform shell"
    statement = "The platform shell reports facts from the operating system and carries out instructions, and the player core makes every playback decision."
    description = "A branch that changes the playback state or the saved data belongs to the player core."
}

ext.PermanentRequirement("FP-PLAT-002") {
    title = "Release invariants"
    statement = "Every release build keeps the names, versions and settings that Android needs to load and start the app."
}

ext.PermanentRequirement("FP-PLAT-003") {
    title = "Conformance driver"
    statement = "Every implementation has a headless program that speaks the TCK wire protocol and declares the specification edition it implements."
}

impl.Bind(ref.requirement("FP-PLAT-001")) {
    unverified = [impl.Gap {reason = "No check looks for playback decisions in the shell, so one could be added unnoticed."}]
}

impl.Bind(ref.requirement("FP-PLAT-003")) {
    verified_by = [
        impl.symbol("test_handshake_declares_the_edition", file = "tck/conformance.py")
        impl.symbol("test_unsupported_wire_version_is_refused", file = "tck/conformance.py")
        impl.symbol("test_shutdown_ends_the_process", file = "tck/conformance.py")
    ]
}

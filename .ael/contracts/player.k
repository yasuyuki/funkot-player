import ael
import ael.ref

ael.Component("player_core") {
    title = "Player core"
    statement = "Decides playback, saves its data and renders sound without depending on an operating system or a user interface."
    description = "Control Core handles commands, state and saving. Library coordinates scans, corrections and background analysis. RenderStep supplies sound to the audio callback without I/O."
    implements = [ref.interface("tck_wire")]
    satisfies = [
        ref.requirement("FP-ORCH-001"), ref.requirement("FP-ORCH-002"), ref.requirement("FP-ORCH-003")
        ref.requirement("FP-ORCH-004"), ref.requirement("FP-ORCH-005"), ref.requirement("FP-ORCH-006")
        ref.requirement("FP-ORCH-007"), ref.requirement("FP-ORCH-008"), ref.requirement("FP-ORCH-009")
        ref.requirement("FP-ORCH-010"), ref.requirement("FP-ORCH-011"), ref.requirement("FP-ORCH-012")
        ref.requirement("FP-ORCH-013"), ref.requirement("FP-ORCH-014"), ref.requirement("FP-ORCH-015")
        ref.requirement("FP-ORCH-016"), ref.requirement("FP-ORCH-017"), ref.requirement("FP-ORCH-018")
        ref.requirement("FP-DATA-001"), ref.requirement("FP-DATA-002"), ref.requirement("FP-DATA-003")
        ref.requirement("FP-DATA-004"), ref.requirement("FP-DATA-005"), ref.requirement("FP-DATA-006")
        ref.requirement("FP-DATA-007"), ref.requirement("FP-DATA-008"), ref.requirement("FP-DATA-009")
        ref.requirement("FP-DATA-010"), ref.requirement("FP-DATA-016"), ref.requirement("FP-DATA-017")
        ref.requirement("FP-DATA-018"), ref.requirement("FP-DATA-019"), ref.requirement("FP-DATA-020")
        ref.requirement("FP-DATA-021"), ref.requirement("FP-DATA-022")
        ref.requirement("FP-AUD-002"), ref.requirement("FP-AUD-003")
        ref.requirement("FP-PLAT-003")
    ]
}

ael.Component("platform_shell") {
    title = "Platform shell"
    statement = "Connects the player core to the audio device, files, clock and media controls of one operating system."
    satisfies = [
        ref.requirement("FP-AUD-001"), ref.requirement("FP-AUD-004")
        ref.requirement("FP-PLAT-001"), ref.requirement("FP-PLAT-002")
    ]
}

ael.Decision("contracts_outlive_bindings") {
    title = "Contracts outlive bindings"
    statement = "Contracts in .ael/contracts and the TCK describe any implementation, and .ael/bindings ties them to the current one."
    description = """A rebuilt player keeps .ael/contracts, spec/schemas and tck, and replaces .ael/bindings.
JSON formats belong to spec/schemas, observable behavior to tck, and state models to verification."""
    rationale = "The player will be rebuilt more than once, possibly in another language, and the user's data and the behavior they rely on must survive."
    governs = [ref.component("player_core"), ref.component("platform_shell"), ref.component("tck")]
    rejected_alternatives = {
        prose_specification = "No check notices when a prose specification and the player drift apart."
        current_player_as_reference = "The current player has known defects, and every rebuild would have to copy them."
        rust_unit_tests = "They call internal functions, so an implementation in another language could not run them."
    }
}

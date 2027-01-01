import ael
import ael.impl
import ael.ref

ael.Component("tck") {
    title = "Conformance test kit"
    statement = "Drives any implementation of the player as a separate process and decides whether it conforms."
    description = "It needs only Python 3 and its standard library, on Windows and Linux. Trace validation also needs Java and the pinned TLC."
    consumes = [ref.interface("tck_wire")]
}

impl.Bind(ref.component("tck")) {owns = [impl.glob("tck/**")]}

ael.Interface("tck_wire") {
    mechanism = "wire"
    title = "TCK wire protocol"
    statement = "The harness sends one JSON object per line on stdin and the implementation answers each request on stdout."
    description = """spec/schemas/tck-wire.schema.json defines every message. The first request is a handshake.
Nothing but messages may appear on stdout. Diagnostics go to stderr."""
    compatibility = "The harness and the implementation must agree on wire_version, which changes separately from the specification edition."
    delivery = "ordered, with one response per request"
}

impl.Bind(ref.interface("tck_wire")) {
    code = [impl.symbol("Sut.request", file = "tck/sut.py")]
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_broken_handshake_fails")
        impl.symbol("SelfSensitivityTest::test_unsupported_version_must_be_refused")
        impl.symbol("SelfSensitivityTest::test_malformed_output_fails")
        impl.symbol("SelfSensitivityTest::test_unclean_shutdown_fails")
    ]
}

ael.Operation(ref.component("tck"), "run_suite") {
    title = "Run the conformance tests"
    statement = "Runs every test against a new process of the implementation and fails unless each result is the expected one."
    description = """A test may need one optional capability. The run skips it when the handshake does not declare that capability, and a skip is not a failure.
A missing required capability is a failure."""
    errors = {
        not_conforming = "A test failed that the ledger does not list."
        xpass = "A test passed that the ledger lists as a known defect."
        not_isolated = "The run changed the checkout or left its directory in use."
        setup_failed = "The ledger is invalid, the program cannot start or Git cannot read the checkout."
    }
    preserves = [ref.invariant("tck_runs_are_isolated"), ref.invariant("xfail_ends_with_the_defect"), ref.invariant("tck_rejects_broken_players")]
}

impl.Bind(ref.component("tck").operation("run_suite")) {
    code = [impl.symbol("run_suite", file = "tck/runner.py")]
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_conforming_sut_passes")
        impl.symbol("SelfSensitivityTest::test_missing_program_stops_the_run")
        impl.symbol("SelfSensitivityTest::test_undeclared_optional_capability_skips_only_its_tests")
        impl.symbol("SelfSensitivityTest::test_capability_gate_hides_no_failure", purpose = "A declared but broken feature, an invalid handshake, a crash and a changed checkout still fail, and a misspelt capability is refused.")
    ]
}

ael.Operation(ref.component("tck"), "run_dst") {
    title = "Run seeded simulations"
    statement = "Runs random command sequences from fixed or new seeds and fails when a playback or library rule breaks."
    description = "A failure leaves its seed, commands and trace, and the same seed and steps reproduce it."
    errors = {
        rule_broken = "A rule broke at a step of a seed."
        not_isolated = "The run changed the checkout or left its directory in use."
        setup_failed = "The ledger is invalid, the program cannot start or Git cannot read the checkout."
    }
    preserves = [ref.invariant("tck_runs_are_isolated"), ref.invariant("tck_rejects_broken_players")]
}

impl.Bind(ref.component("tck").operation("run_dst")) {
    code = [impl.symbol("run_dst", file = "tck/runner.py"), impl.symbol("simulate", file = "tck/dst.py")]
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_simulation_accepts_a_conforming_player")
        impl.symbol("SelfSensitivityTest::test_simulation_failure_can_be_reproduced")
    ]
}

ael.Operation(ref.component("tck"), "validate_traces") {
    title = "Validate traces against the models"
    statement = "Replays recorded control traces on seven TLA+ models and fails unless each model accepts them and keeps its rules."
    description = "A trace that lost an event, or that contains a command outside its model, is a failure and not a pass."
    errors = {
        rejected = "A model has no behaviour for a trace, or one of its rules broke during the replay."
        xpass = "A model accepted a trace that the ledger lists as a known defect."
        unusable = "A trace is incomplete or outside its model."
        setup_failed = "Java or the pinned TLC is missing, or TLC could not finish."
    }
    preserves = [ref.invariant("tck_runs_are_isolated"), ref.invariant("xfail_ends_with_the_defect"), ref.invariant("tck_rejects_broken_players")]
}

impl.Bind(ref.component("tck").operation("validate_traces")) {
    code = [impl.symbol("validate", file = "tck/trace_validation.py"), impl.symbol("Tlc.check", file = "tck/tlc.py")]
    verified_by = [
        impl.symbol("TraceValidationTest::test_every_event_is_converted")
        impl.symbol("TraceValidationTest::test_unusable_traces_are_refused")
        impl.symbol("TraceValidationTest::test_models_match_their_profiles_and_tests")
        impl.symbol("TraceValidationTest::test_both_tlc_pins_agree")
        impl.symbol("self_check", file = "tck/trace_validation.py", purpose = "Replays a conforming fake, broken fakes and edited traces, and breaks each port model.")
    ]
}

ael.Invariant("tck_runs_are_isolated") {
    title = "Isolated runs"
    statement = "Each test process starts in a new empty directory that is removed afterwards, and no test changes the repository checkout."
    description = "No ledger entry covers a changed checkout. Outside a Git checkout, the runner says that it skipped the comparison."
    scope = [ref.component("tck")]
}

impl.Bind(ref.invariant("tck_runs_are_isolated")) {
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_each_run_gets_a_new_directory_and_removes_it")
        impl.symbol("SelfSensitivityTest::test_checkout_change_fails", purpose = "Adds, edits, stages and commits files, including a file that was already edited before the run.")
        impl.symbol("SelfSensitivityTest::test_xfail_does_not_cover_a_checkout_change")
    ]
    unverified = [impl.Gap {reason = "The runner does not notice a write inside an existing ignored directory or outside the checkout."}]
}

ael.Invariant("xfail_ends_with_the_defect") {
    category = "consistency"
    title = "Temporary expected failures"
    statement = "A listed defect names its requirement, Issue and removal condition, and the run fails as soon as its test passes."
    scope = [ref.component("tck")]
}

impl.Bind(ref.invariant("xfail_ends_with_the_defect")) {
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_xpass_fails")
        impl.symbol("SelfSensitivityTest::test_listed_failure_is_expected")
        impl.symbol("SelfSensitivityTest::test_listed_failure_covers_no_other_test")
        impl.symbol("SelfSensitivityTest::test_invalid_ledger_stops_the_run", purpose = "Rejects missing members, malformed requirement IDs, unknown tests and repeated entries.")
    ]
}

ael.Invariant("tck_rejects_broken_players") {
    category = "consistency"
    title = "Sensitive tests"
    statement = "For each conformance test, the TCK includes a deliberately broken implementation that the test must reject."
    scope = [ref.component("tck")]
}

impl.Bind(ref.invariant("tck_rejects_broken_players")) {
    verified_by = [
        impl.symbol("SelfSensitivityTest::test_broken_handshake_fails")
        impl.symbol("SelfSensitivityTest::test_unsupported_version_must_be_refused")
        impl.symbol("SelfSensitivityTest::test_unclean_shutdown_fails")
        impl.symbol("SelfSensitivityTest::test_crash_and_silence_fail")
        impl.symbol("SelfSensitivityTest::test_broken_audio_fails")
        impl.symbol("SelfSensitivityTest::test_broken_persistence_fails")
        impl.symbol("SelfSensitivityTest::test_broken_control_trace_fails")
        impl.symbol("SelfSensitivityTest::test_broken_control_fails")
        impl.symbol("SelfSensitivityTest::test_every_control_test_and_fault_is_covered")
        impl.symbol("SelfSensitivityTest::test_broken_tags_fail")
        impl.symbol("SelfSensitivityTest::test_every_tags_test_and_fault_is_covered")
        impl.symbol("SelfSensitivityTest::test_broken_now_playing_and_labeling_fail")
        impl.symbol("SelfSensitivityTest::test_every_now_playing_and_labeling_test_and_fault_is_covered")
        impl.symbol("SelfSensitivityTest::test_broken_import_fails")
        impl.symbol("SelfSensitivityTest::test_every_import_test_and_fault_is_covered")
        impl.symbol("SelfSensitivityTest::test_simulation_rejects_broken_players")
        impl.symbol("SelfSensitivityTest::test_simulation_rejects_every_broken_tag_rule")
        impl.symbol("SelfSensitivityTest::test_simulation_rejects_every_broken_import_rule")
        impl.symbol("SchemasTest::test_control_snapshot_rejects_near_misses")
        impl.symbol("SchemasTest::test_audio_wire_rejects_near_misses")
        impl.symbol("SchemasTest::test_every_schema_uses_supported_keywords", purpose = "Refuses a schema rule that the validator would otherwise ignore.")
    ]
}

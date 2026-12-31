import ael
import ael.impl
import ael.ref

ael.Component("tck") {
    title = "Conformance test kit"
    statement = "Drives any implementation of the player as a separate process and decides whether it conforms."
    description = "It needs only Python 3 and its standard library, on Windows and Linux."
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
        impl.symbol("SchemasTest::test_audio_wire_rejects_near_misses")
        impl.symbol("SchemasTest::test_every_schema_uses_supported_keywords", purpose = "Refuses a schema rule that the validator would otherwise ignore.")
    ]
}

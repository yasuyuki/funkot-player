"""Run the conformance tests (TCK) against any implementation of spec/."""

import argparse
import random
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # A run leaves the checkout unchanged.

import dst
from conformance import CASES, CapabilityNotDeclared, DefectObserved
from json_schema import Schema, parse
from sut import Checkout, ConformanceFailure, IsolationFailure, SetupError, isolated_sut, split_command

EXIT_STATUS = """\
exit status:
  0  every test passed, failed as the ledger expects, or was skipped because the
     implementation does not declare the optional capability that the test needs
  1  a test failed, a ledger entry passed (XPASS), or a run was not isolated
  2  the harness could not run: bad arguments, ledger or --sut command
"""


def load_ledger(path, cases):
    """Return the entries by test ID. Refuse an entry that no test can clear."""
    try:
        ledger = parse(Path(path).read_text(encoding="utf-8"))
        Schema.load("xfail-ledger").validate(ledger)
        requirements = {case.test_id: case.req_id for case in cases}
        entries = {}
        for entry in ledger["entries"]:
            test_id = entry["test_id"]
            if test_id not in requirements:
                raise ValueError(f"no test has the ID {test_id!r}")
            if entry["req_id"] != requirements[test_id]:
                raise ValueError(f"{test_id} checks {requirements[test_id]}, not {entry['req_id']}")
            if test_id in entries:
                raise ValueError(f"{test_id} has two entries")
            entries[test_id] = entry
    except (OSError, ValueError) as error:
        raise SetupError(f"{path}: {error}") from error
    return entries


def run_case(case, argv, checkout, timeout, expected):
    """Run one test and return (accepted, outcome, detail)."""
    try:
        with isolated_sut(argv, checkout, timeout) as sut:
            case.execute(sut)
    except CapabilityNotDeclared as absence:
        return True, "SKIP", str(absence)
    except ConformanceFailure as failure:
        detail = f"{failure}\n{failure.diagnostics}".rstrip()
        # Only the listed defect is expected, not another failure of the same test.
        exact = case.test_id.startswith(
            ("persistence.", "control.", "tags.", "now_playing.", "labeling.", "import."))
        if expected and (not exact or isinstance(failure, DefectObserved)):
            return True, "XFAIL", f"#{expected['issue']}: {detail}"
        return False, "FAIL", detail
    except IsolationFailure as failure:
        return False, "NOT ISOLATED", str(failure)
    if expected:
        condition = expected["removal_condition"]
        return False, "XPASS", f"remove the ledger entry for #{expected['issue']} ({condition})"
    return True, "PASS", ""


def run_suite(command, ledger, repo_root, timeout):
    argv = split_command(command)
    entries = load_ledger(ledger, CASES)
    checkout = Checkout(repo_root)
    if not checkout.is_git:
        print(f"checkout check skipped: {checkout.root} is not in a Git checkout")
    accepted_all = True
    for case in CASES:
        accepted, outcome, detail = run_case(
            case, argv, checkout, timeout, entries.get(case.test_id)
        )
        accepted_all &= accepted
        print(f"{outcome} {case.test_id} [{case.req_id}]", flush=True)
        if detail:
            print("    " + detail.replace("\n", "\n    "), flush=True)
    return 0 if accepted_all else 1


def run_dst(options):
    """Run the seeds that the options select instead of the tests."""
    argv = split_command(options.sut)
    known = tuple(load_ledger(options.xfail, CASES))
    profiles = [options.dst_profile] if options.dst_profile else list(dst.PROFILES)
    if options.dst_explore:
        seeds = [random.SystemRandom().randrange(2**32) for _ in range(options.dst_explore)]
        pairs = [(profiles[i % len(profiles)], seed) for i, seed in enumerate(seeds)]
    elif options.dst_seeds:
        pairs = [(profile, seed) for profile in profiles for seed in options.dst_seeds]
    else:
        pairs = [pair for pair in dst.fixed_seeds() if pair[0] in profiles]
    artifacts = options.dst_artifacts or Path(tempfile.gettempdir()) / "funkot-tck-dst"
    passed = dst.run_seeds(pairs, argv, Checkout(options.repo_root), options.timeout,
                           options.dst_steps, known, artifacts)
    return 0 if passed else 1


def self_check():
    """Prove that the TCK accepts a conforming fake SUT and rejects every broken one."""
    import test_self_sensitivity

    suite = unittest.defaultTestLoader.loadTestsFromModule(test_self_sensitivity)
    result = unittest.TextTestRunner(stream=sys.stdout, verbosity=2).run(suite)
    return 0 if result.testsRun and result.wasSuccessful() and not result.skipped else 1


def positive_seconds(text):
    value = float(text)
    if not 0 < value < float("inf"):
        raise ValueError
    return value


def positive_integer(text):
    value = int(text)
    if value < 1:
        raise ValueError
    return value


def main(arguments=None):
    parser = argparse.ArgumentParser(
        description=__doc__, epilog=EXIT_STATUS,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument(
        "--sut", metavar="COMMAND",
        help="start the implementation under test. Each test starts it in a new empty directory, "
        "also named by FUNKOT_TCK_WORKDIR, so give absolute paths for its arguments",
    )
    mode.add_argument(
        "--self-check", action="store_true",
        help="run the TCK against deliberately broken fakes instead",
    )
    parser.add_argument(
        "--xfail", metavar="LEDGER", default=Path(__file__).with_name("xfail.json"),
        help="expected-failure ledger (default: xfail.json beside this script)",
    )
    parser.add_argument(
        "--repo-root", metavar="DIR", default=".",
        help="Git checkout that no test may change (default: current directory)",
    )
    parser.add_argument(
        "--timeout", metavar="SECONDS", type=positive_seconds, default=30.0,
        help="longest wait for each answer (default: 30)",
    )
    seeded = parser.add_argument_group(
        "seeded simulation (DST)", "runs random command sequences instead of the tests")
    source = seeded.add_mutually_exclusive_group()
    source.add_argument(
        "--dst-seeds", metavar="SEED", type=int, nargs="*",
        help="run these seeds, or without a value the fixed seeds of dst_seeds.json",
    )
    source.add_argument(
        "--dst-explore", metavar="N", type=positive_integer, help="run N new random seeds")
    seeded.add_argument(
        "--dst-profile", choices=dst.PROFILES, help="commands to choose from (default: every profile)")
    seeded.add_argument(
        "--dst-steps", metavar="N", type=positive_integer, default=dst.STEPS,
        help="commands per seed (default: %(default)s)",
    )
    seeded.add_argument(
        "--dst-artifacts", metavar="DIR", type=Path,
        help="where a failed seed leaves its commands and trace (default: in the temporary directory)",
    )
    options = parser.parse_args(arguments)
    simulates = options.dst_seeds is not None or options.dst_explore is not None
    if options.self_check:
        if simulates:
            parser.error("the DST options need --sut")
        return self_check()
    try:
        if simulates:
            return run_dst(options)
        return run_suite(options.sut, options.xfail, options.repo_root, options.timeout)
    except SetupError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    # A SUT can report text that the console encoding lacks.
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.exit(main())

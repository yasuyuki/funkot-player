"""Run the conformance tests (TCK) against any implementation of spec/."""

import argparse
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # A run leaves the checkout unchanged.

from conformance import CASES, DefectObserved
from json_schema import Schema, parse
from sut import Checkout, ConformanceFailure, IsolationFailure, SetupError, isolated_sut, split_command

EXIT_STATUS = """\
exit status:
  0  every test passed, or failed as the ledger expects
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
            case.run(sut)
    except ConformanceFailure as failure:
        detail = f"{failure}\n{failure.diagnostics}".rstrip()
        if expected and (not case.test_id.startswith("persistence.") or isinstance(failure, DefectObserved)):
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
    options = parser.parse_args(arguments)
    if options.self_check:
        return self_check()
    try:
        return run_suite(options.sut, options.xfail, options.repo_root, options.timeout)
    except SetupError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    # A SUT can report text that the console encoding lacks.
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.exit(main())

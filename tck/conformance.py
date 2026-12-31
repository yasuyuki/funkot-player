"""The conformance tests. Each one drives a fresh SUT process.

AEL pins the body of every test_* function in .ael/ael.pins.
"""

from dataclasses import dataclass
from typing import Callable

from json_schema import ValidationError
from sut import SPEC_EDITION, WIRE, WIRE_VERSION, ConformanceFailure


@dataclass(frozen=True)
class Case:
    test_id: str
    req_id: str
    run: Callable


def _expect(reply, definition):
    try:
        WIRE.validate(reply, definition)
    except ValidationError as error:
        raise ConformanceFailure(f"expected {definition}, got {reply}: {error}") from error


def _handshake(sut):
    reply = sut.request("handshake", wire_version=WIRE_VERSION)
    _expect(reply, "handshake_ok")
    return reply


def test_handshake_declares_the_edition(sut):
    reply = _handshake(sut)
    if reply["spec_edition"] != SPEC_EDITION:
        raise ConformanceFailure(f"spec_edition is {reply['spec_edition']}, not {SPEC_EDITION}")


def test_unsupported_wire_version_is_refused(sut):
    reply = sut.request("handshake", wire_version=WIRE_VERSION + 1)
    _expect(reply, "unsupported_version_res")


def test_shutdown_ends_the_process(sut):
    _handshake(sut)
    _expect(sut.request("shutdown"), "shutdown_ok")
    sut.expect_exit()


CASES = (
    Case("wire.handshake", "FP-PLAT-003", test_handshake_declares_the_edition),
    Case("wire.unsupported_version", "FP-PLAT-003", test_unsupported_wire_version_is_refused),
    Case("wire.shutdown", "FP-PLAT-003", test_shutdown_ends_the_process),
)

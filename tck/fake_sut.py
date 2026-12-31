"""A SUT that conforms, or breaks one rule named on its command line.

test_self_sensitivity.py runs it to prove that the TCK notices each broken rule.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

HANDSHAKE_FAULTS = {
    "wrong_wire_version": {"wire_version": 2},
    "boolean_wire_version": {"wire_version": True},
    "wrong_edition": {"spec_edition": "2.0.0"},
    "undeclared_handshake": {"capabilities": []},
    "wrong_id": {"id": "another"},
    "undocumented_member": {"extra": 1},
}
CHECKOUT_FAULTS = {
    # Fault: (file in the checkout, Git commands to run after writing it)
    "adds_file": ("stray.txt", []),
    "adds_ignored_file": ("ignored.txt", []),
    "changes_file": ("tracked.txt", []),
    "changes_dirty_file": ("dirty.txt", []),
    "stages_file": ("dirty.txt", [["add", "dirty.txt"]]),
    "commits_file": ("dirty.txt", [["add", "dirty.txt"], ["commit", "-qm", "stray"]]),
}


def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def claim_workdir():
    """Refuse to work unless the harness gave this process a new directory of its own."""
    workdir = Path(os.environ["FUNKOT_TCK_WORKDIR"])
    if not Path.cwd().samefile(workdir) or any(workdir.iterdir()):
        sys.exit("the working directory is not a new directory of this run")
    (workdir / "state.json").write_text("{}", encoding="utf-8")
    return workdir


def change_checkout(fault, checkout):
    name, commands = CHECKOUT_FAULTS[fault]
    with open(Path(checkout, name), "a", encoding="utf-8") as file:
        file.write("changed by the fake SUT\n")
    for command in commands:
        subprocess.run(["git", "-C", checkout, *command], check=True)


def handshake(request, fault):
    if request["wire_version"] != 1 and fault == "wrong_error_code":
        error = {"code": "invalid_request", "message": "what?"}
        return {"type": "res", "id": request["id"], "ok": False, "error": error}
    if request["wire_version"] != 1 and fault != "accepts_any_version":
        error = {"code": "unsupported_wire_version", "message": "this SUT speaks wire version 1"}
        return {
            "type": "res", "id": request["id"], "ok": False, "wire_version": 1, "error": error,
        }
    reply = {
        "type": "res", "id": request["id"], "ok": True, "wire_version": 1,
        "spec_edition": "1.0.0", "sut_name": "fake", "capabilities": ["handshake"],
    }
    return {**reply, **HANDSHAKE_FAULTS.get(fault, {})}


def main():
    fault = sys.argv[1]
    workdir = claim_workdir()
    if fault == "records_workdir":
        with open(sys.argv[2], "a", encoding="utf-8") as file:
            file.write(f"{workdir}\n")
    if fault in CHECKOUT_FAULTS:
        change_checkout(fault, sys.argv[2])
    if fault == "crashes":
        sys.exit("fake crash report")
    for line in sys.stdin:
        request = json.loads(line)
        if fault == "never_answers":
            time.sleep(60)
        if request["op"] == "shutdown":
            send({"type": "res", "id": request["id"], "ok": True})
            if fault == "talks_after_shutdown":
                send({"type": "event", "ev": "late", "data": {}})
            if fault == "ignores_shutdown":
                time.sleep(60)
            return 3 if fault == "wrong_exit_status" else 0
        if fault == "malformed_json":
            print("{", flush=True)
        if fault == "logs_to_stdout":
            print("starting", flush=True)
        if fault == "sends_event":
            send({"type": "event", "ev": "started", "data": {}})
        send(handshake(request, fault))
    return 0


if __name__ == "__main__":
    sys.exit(main())

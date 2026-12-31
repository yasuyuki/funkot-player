"""A SUT that conforms, or breaks one rule named on its command line.

test_self_sensitivity.py runs it to prove that the TCK notices each broken rule.
"""

import json
import os
import math
import struct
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
        "spec_edition": "1.0.0", "sut_name": "fake", "capabilities": ["handshake", "audio", "persistence", "control"],
    }
    return {**reply, **HANDSHAKE_FAULTS.get(fault, {})}


def audio(request, fault):
    def bits(value):
        return struct.unpack(">I", struct.pack(">f", value))[0]

    def sample(word):
        return struct.unpack(">f", struct.pack(">I", word))[0]

    inputs = request["samples"]
    reply = {"type": "res", "id": request["id"], "ok": True}
    if request["op"] == "seal":
        values = [sample(word) for word in inputs]
        sealed = [bits(0 if math.isnan(v) else max(-1, min(1, v))) for v in values]
        return {**reply, "samples": inputs if fault == "no_seal" else sealed}

    frames = request["frames"]
    count = len(inputs) // 2
    miss = request["lock_miss"]
    reply.update(render_lock_misses=math.ceil(count / frames) if miss else 0,
                 render_lock_missed_frames=count if miss else 0, events_dropped=0)
    if miss or request["paused"]:
        if fault == "lost_miss":
            reply["render_lock_misses"] = 0
        reply["samples"] = inputs if fault == "unsafe_return" else [0] * len(inputs)
        return reply

    rate = request["sample_rate"]
    full = max(1, round(rate / 100) - 1)
    level = 0
    out = []
    gain = 1
    step = 0
    for i in range(0, len(inputs), 2):
        if fault == "reset_fade" and i % (frames * 2) == 0:
            level = 0
        left, right = map(sample, inputs[i:i+2])
        if not math.isfinite(left) or not math.isfinite(right):
            out.extend([0, 0])
            continue
        fade = level / full
        if left or right:
            level = min(level + 1, full)
        peak = max(abs(left), abs(right)) * fade
        gain = min(1, gain + step)
        if peak * gain > 1:
            gain = 1 / peak
            step = (1 - gain) / rate
        out.extend([bits(left * fade * gain), bits(right * fade * gain)])
    reply["samples"] = out
    return reply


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
    seq = 0
    state = {"phase": "idle"}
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
        if request["op"] == "control":
            seq += 1
            command = request["command"]
            op = command.get("action", command["kind"])
            outcome = "accepted"
            if op == "observe":
                outcome = "snapshot"
            elif op == "start":
                state.update(phase="starting")
            elif op == "audio_pull":
                if state.get("audition") == "auditioning":
                    state.update(audition_frames=command["frames"])
                    if fault == "main_not_frozen":
                        state["main_polls"] += 1
                else:
                    state.update(phase="playing", main_frames=command["frames"], main_polls=1, plays=1)
            elif op == "pause":
                state.update(phase="paused")
            elif op == "audition":
                state.update(audition="auditioning")
            elif op == "resume_autodj":
                state.update(phase="playing", audition="idle")
            elif op == "media_session":
                state.update(resume_owed=command["event"] == "interruption_began")
            elif op == "switch_source":
                if command["source"] == 8:
                    outcome = "rejected"
                else:
                    state.update(source=command["source"])
            elif op == "crash_restart":
                outcome = "crashed"
                state.update(phase="idle")
            dropped = int(fault == "dropped_trace")
            trace = {"v": 1, "seq": 1 if fault == "repeat_seq" else seq,
                     "run_id": request["run_id"], "actor": "control", "ev": outcome, "op": op,
                     "data": {"command": command, "snapshot": state, "dropped": dropped}}
            if fault == "invalid_trace":
                trace["actor"] = "unknown"
            if fault != "missing_trace":
                send({"type": "event", "ev": "trace", "data": trace})
            send({"type": "res", "id": request["id"], "ok": True, "snapshot": state,
                  "outcome": outcome, "dropped": dropped, "error": None})
        elif request["op"] == "progress":
            vectors = json.loads(Path(__file__).with_name("persistence_progress.json").read_text(encoding="utf-8"))
            results = [v["expected"] for v in vectors]
            for i, vector in enumerate(vectors):
                data = vector["input"]
                if fault == "consume_passive" and data.get("event") == "passive" and data["domain"] == "playlist":
                    results[i] = [True, False, "started"]
                if fault == "consume_reserve" and "reserve" in data.get("event", {}) and data["present"]:
                    results[i] = [False, True]
                if fault == "ignore_conflict" and results[i] == "conflict":
                    results[i] = "catalog"
                if fault == "replace_identity" and data["domain"] == "identity" and data["existing"] is not None:
                    results[i] = ["create", 1, 1]
            send({"type": "res", "id": request["id"], "ok": True, "results": results})
        elif request["op"] == "persistence":
            fixtures = json.loads(Path(__file__).with_name("persistence.json").read_text(encoding="utf-8"))
            scenario = request["scenario"]
            observed = fixtures[scenario]["expected"]
            if fault == "wrong_legacy_scope" and scenario == "legacy_corrupt":
                observed["scope"] = "playback-state.json"
            if fault == "break_session" and scenario == "session":
                observed["retry"] = False
            elif fault == "break_" + scenario:
                observed["originals"] = not observed["originals"]
            send({"type": "res", "id": request["id"], "ok": True, "observed": observed})
        elif request["op"] in ("seal", "pull"):
            send(audio(request, fault))
        else:
            send(handshake(request, fault))
    return 0


if __name__ == "__main__":
    sys.exit(main())

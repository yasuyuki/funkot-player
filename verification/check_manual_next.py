"""Check the manual-Next model (#164) against the archived player revision."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

import check_source_switch as shared
from check_transport_phase import function_bodies, layout_free

SPEC = "verification/manual_next/ManualNext.tla"
CONFIG = "verification/manual_next/ManualNext.cfg"
SOURCE = "src-tauri/src/lib.rs"
CORE = "player-core/src/control_core.rs"
RENDER = "player-core/src/render_step.rs"
PLAYER_SOURCES = (SOURCE, CORE, RENDER, SPEC, CONFIG, "verification/check_manual_next.py")

RULES = (
    "SentNextNotStuck",
    "PressNotLost",
    "OneTrackPerPress",
    "PausedSwitchFreesButton",
    "NoSendDuringDecode",
)
# Rules the code at the sync commit breaks. Each must still break; every
# other rule must hold. Remove a rule here only with the fix that makes it
# hold.
FINDINGS = ()
CODE = '  Break = "none"\n'
# Sensitivity: each deliberate break of the code must break its rule.
VARIANTS = (
    ("no_forget", "SentNextNotStuck"),
    ("unlocked", "SentNextNotStuck"),
    ("no_waiter", "PressNotLost"),
    ("no_current_check", "OneTrackPerPress"),
    ("no_busy_check", "NoSendDuringDecode"),
    ("one_flag", "NoSendDuringDecode"),
    ("no_switch_refresh", "OneTrackPerPress"),
    ("no_switch_publish", "PausedSwitchFreesButton"),
)

# Every write to the shared state outside #[cfg(test)] modules, by enclosing
# function. A new, moved or removed writer fails the check until the model
# accounts for it.
# Any atomic method other than load counts as a write.
ATOMIC_WRITE = re.compile(
    r"\b(MANUAL_NEXT_PENDING|MANUAL_NEXT_IN_FLIGHT|MANUAL_NEXT_EXPECTED_INDEX|NEXT_PREPARED"
    r"|LIBRARY_ANALYSIS_BUSY)\s*\.\s*(?!load\b)(\w+)\(", re.IGNORECASE
)
CALLS = (
    "claim_analysis()",
    "nav_tx.try_send(",
    ".send_next(",
    "forget_discarded_manual_next()",
    "dispatch_manual_next(",
    "switch_while_paused(",
    "publish_paused_engine(",
)
WRITERS = {
    "request_skip_next": {"MANUAL_NEXT_PENDING.store(": 4, "dispatch_manual_next(": 1},
    "press_manual_next": {
        "MANUAL_NEXT_EXPECTED_INDEX.store(": 1,
        "MANUAL_NEXT_PENDING.store(": 1,
        "dispatch_manual_next(": 1,
    },
    "forget_discarded_manual_next": {
        "NEXT_PREPARED.store(": 1,
        "MANUAL_NEXT_IN_FLIGHT.store(": 1,
    },
    "commit_future_update_on": {"forget_discarded_manual_next()": 1},
    "publish_next_state": {
        "NEXT_PREPARED.store(": 1,
        "MANUAL_NEXT_PENDING.store(": 1,
        "MANUAL_NEXT_IN_FLIGHT.store(": 1,
    },
    "dispatch_manual_next": {
        "MANUAL_NEXT_PENDING.store(": 3,
        "MANUAL_NEXT_IN_FLIGHT.store(": 2,
        ".send_next(": 1,
        "switch_while_paused(": 1,
    },
    "switch_while_paused": {
        "MANUAL_NEXT_IN_FLIGHT.store(": 1,
        "MANUAL_NEXT_PENDING.store(": 1,
        "publish_paused_engine(": 2,
    },
    "send_next": {"nav_tx.try_send(": 1},
    "refresh_next_while_paused": {"publish_paused_engine(": 1},
    "claim_analysis": {"LIBRARY_ANALYSIS_BUSY.fetch_add(": 1},
    "drop": {"LIBRARY_ANALYSIS_BUSY.fetch_sub(": 1},
    "decode_for_analysis": {"claim_analysis()": 1},
}
SOURCE_REFERENCE_COUNT = 59
SOURCE_REFERENCE = re.compile(
    r"\\\*\s+(?P<file>lib|control_core|render_step)\.rs:(?P<function>[A-Za-z_][A-Za-z0-9_]*)\s+\|\s+(?P<fragment>.+?)\s*$"
)


def validate_source_references(tree, expected_count=SOURCE_REFERENCE_COUNT):
    sources = {"lib": function_bodies((tree / SOURCE).read_text(encoding="utf-8"))}
    references = 0
    for line_number, line in enumerate((tree / SPEC).read_text(encoding="utf-8").splitlines(), start=1):
        if "\\* lib.rs" not in line and "\\* render_step.rs" not in line and "\\* control_core.rs" not in line:
            continue
        match = SOURCE_REFERENCE.search(line)
        location = f"ManualNext.tla:{line_number}"
        if match is None:
            raise RuntimeError(f"source reference {location} must read '<file>.rs:<fn> | <fragment>'")
        if match["file"] not in sources:
            path = CORE if match["file"] == "control_core" else RENDER
            sources[match["file"]] = function_bodies((tree / path).read_text(encoding="utf-8"))
        bodies = sources[match["file"]]
        function, fragment = match["function"], match["fragment"]
        if function not in bodies:
            raise RuntimeError(f"source reference {location} names fn {function}, which the source no longer defines")
        if not any(layout_free(fragment) in layout_free(body) for body in bodies[function]):
            raise RuntimeError(f"source reference {location} expects fn {function} to contain {fragment!r}")
        references += 1
    if references != expected_count:
        raise RuntimeError(f"ManualNext.tla: expected {expected_count} source references but found {references}")
    return references


def validate_writers(tree, expected=WRITERS):
    text = (tree / SOURCE).read_text(encoding="utf-8")
    text += "\n" + (tree / CORE).read_text(encoding="utf-8")
    bodies = function_bodies(text)
    found = {}
    for name, texts in bodies.items():
        counts = {}
        for body in texts:
            for atomic, method in ATOMIC_WRITE.findall(body):
                write = f"{atomic.upper()}.{method}("
                counts[write] = counts.get(write, 0) + 1
        for write in CALLS:
            # A function's own name in its signature is not a call.
            count = sum(layout_free(body).count(write) for body in texts)
            if write.endswith("(") and write == f"{name}(":
                count -= sum(write in layout_free(body.split("{", 1)[0]) for body in texts)
            if write == "claim_analysis()" and name == "claim_analysis":
                count -= len(texts)
            if count:
                counts[write] = count
        if counts:
            found[name] = counts
    if found != expected:
        raise RuntimeError(
            f"manual Next writers changed: expected {expected}, found {found}; "
            "audit each writer against ManualNext.tla"
        )
    return found


def config_for(cfg, rules, code=CODE):
    head, separator, _ = cfg.partition("INVARIANTS\n")
    if not separator:
        raise RuntimeError("ManualNext.cfg has no INVARIANTS section")
    if head.count(CODE) != 1:
        raise RuntimeError('ManualNext.cfg must set Break = "none" once')
    return head.replace(CODE, code) + separator + "".join(f"  {rule}\n" for rule in ("TypeOK",) + tuple(rules))


def check_rules(tree, out, java, jar, cfg, started, rules=RULES, findings=FINDINGS):
    results = {}
    passing = tuple(rule for rule in rules if rule not in findings)
    combined_results = {}
    if len(passing) > 1:
        try:
            combined = shared.run_tlc(
                tree, out, java, jar, "rules", config_for(cfg, passing), started, None, spec=SPEC
            )
            combined_log = out / "rules.log"
            for rule in passing:
                if combined_log.exists():
                    shutil.copy2(combined_log, out / f"{rule}.log")
                combined_results[rule] = dict(combined)
        except RuntimeError as error:
            if "deadline exceeded" in str(error):
                raise
            # Fall back to checking each passing rule separately so any violation gets its own trace.
            combined_results = {}
    for rule in rules:
        if rule in combined_results:
            results[rule] = combined_results[rule]
            continue
        violation = f"Invariant {rule} is violated" if rule in findings else None
        results[rule] = shared.run_tlc(
            tree, out, java, jar, rule, config_for(cfg, (rule,)), started, violation, spec=SPEC
        )
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--jar",
        type=Path,
        default=Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache"))
        / "funkot-verification/tla2tools-1.7.4.jar",
        help="TLC jar prepared by check_source_switch.py --setup",
    )
    parser.add_argument("--java", default="java", help="Java 25 executable")
    parser.add_argument("--output", type=Path, help="new or empty evidence directory")
    args = parser.parse_args()

    player_root = Path(__file__).resolve().parents[1]
    out = args.output or Path(tempfile.mkdtemp(prefix="manual-next-proof-"))
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        parser.error("evidence directory is not empty; prior evidence is unchanged and no proof ran")
    summary = {"status": "FAIL"}
    summary_path = out / "summary.json"
    summary_path.write_text(json.dumps(summary) + "\n")
    started = time.monotonic()
    try:
        revision = shared.source_revision(player_root, "player")
        summary["revision"] = revision
        with tempfile.TemporaryDirectory(prefix="manual-next-player-") as temporary:
            tree = Path(temporary)
            shared.archive_commit(player_root, revision, tree, "player")
            validate_source_references(tree)
            summary["writers"] = validate_writers(tree)
            summary["sources"] = {name: shared.sha256(tree / name) for name in PLAYER_SOURCES}
            jar = args.jar.resolve(strict=True)
            if shared.sha256(jar) != shared.TLC_SHA256:
                raise RuntimeError("TLC jar does not match the fixed hash")
            java_version = subprocess.check_output([args.java, "-version"], stderr=subprocess.STDOUT, text=True)
            if re.search(r'version "25[."]', java_version) is None:
                raise RuntimeError("Java 25 is required")
            summary["tools"] = {"tlc": "1.7.4", "jar_sha256": shared.TLC_SHA256, "java": java_version.splitlines()[0]}
            cfg = (tree / CONFIG).read_text(encoding="utf-8")
            summary["rules"] = check_rules(tree, out, args.java, jar, cfg, started)
            summary["variants"] = {}
            with concurrent.futures.ThreadPoolExecutor(
                max_workers=min(len(VARIANTS), os.cpu_count() or 4)
            ) as executor:
                futures = [
                    (
                        label,
                        executor.submit(
                            shared.run_tlc,
                            tree,
                            out,
                            args.java,
                            jar,
                            label,
                            config_for(cfg, (rule,), f'  Break = "{label}"\n'),
                            started,
                            f"Invariant {rule} is violated",
                            spec=SPEC,
                        ),
                    )
                    for label, rule in VARIANTS
                ]
                for label, future in futures:
                    summary["variants"][label] = future.result()
            summary["findings"] = list(FINDINGS)
            summary["status"] = "KNOWN_FINDINGS" if FINDINGS else "PASS"
    except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError, tarfile.TarError) as error:
        summary["error"] = str(error)
    summary.update(
        wall_seconds=round(time.monotonic() - started, 3),
        peak_child_bytes=shared.peak_child_bytes(),
    )
    summary_path.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return 0 if summary["status"] in ("PASS", "KNOWN_FINDINGS") else 1


if __name__ == "__main__":
    sys.exit(main())

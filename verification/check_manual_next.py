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

SPEC = "verification/manual_next/ManualNext.tla"
CONFIG = "verification/manual_next/ManualNext.cfg"
SOURCE = "src-tauri/src/lib.rs"
CORE = "player-core/src/control_core.rs"
RENDER = "player-core/src/render_step.rs"
PLAYER_SOURCES = (SOURCE, CORE, RENDER, "player-core/src/library_core/analysis.rs",
                  SPEC, CONFIG, "verification/check_manual_next.py")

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

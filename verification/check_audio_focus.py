"""Check the audio-focus model (#271) against the archived player revision."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import time

import check_source_switch as shared
import check_transport_phase as phase

SPEC = "verification/audio_focus/AudioFocus.tla"
CONFIG = "verification/audio_focus/AudioFocus.cfg"
KOTLIN = "src-tauri/gen/android/app/src/main/java/jp/hatsuboshi/funkotplayer/PlaybackService.kt"
RUST = "src-tauri/src/lib.rs"
SOURCES = {"PlaybackService.kt": KOTLIN, "lib.rs": RUST}
PLAYER_SOURCES = (KOTLIN, RUST, SPEC, CONFIG, "verification/check_audio_focus.py")

# Rules the code at the sync commit breaks. Each must still break; every
# other rule must hold.
FINDINGS = ()
RULES = ("YourPauseStays", "CallGivesMusicBack", "CallPausesMusic")
# Turning off the cancel of one place a listener can press, the resume, or the
# delayed focus must break the rule named, so a pass shows each rule can fail. App
# and session are the code before #271, WaitsForFocus the code before #273.
VARIANTS = {
    "AppCancels": "YourPauseStays",
    "SessionCancels": "YourPauseStays",
    "NotificationCancels": "YourPauseStays",
    "CallEndResumes": "CallGivesMusicBack",
    "WaitsForFocus": "CallPausesMusic",
}

# Assignments to pausedForTransientFocus, and calls that change the pause, by
# enclosing function. A new, moved or removed one fails the check until the
# model accounts for it. onReceive is also counted in its enclosing val.
FLAG_WRITE = re.compile(r"\bpausedForTransientFocus\s*=(?!=)")
FLAG_WRITERS = {
    "listenerPressedFrom": 1,
    "setPausedFromSession": 1,
    "audioFocusListener": 3,
    "becomingNoisyReceiver": 1,
    "onReceive": 1,
    "onStartCommand": 3,
}
PAUSE_CALL = re.compile(r"\bonNativeControl\((?:CONTROL_TOGGLE|CONTROL_PLAY|CONTROL_PAUSE|control)\)")
PAUSE_CALLERS = {
    "setPausedFromSession": 1,
    "audioFocusListener": 3,
    "becomingNoisyReceiver": 1,
    "onReceive": 1,
    "onStartCommand": 3,
}
RUST_PAUSE_CALL = re.compile(r"(?<!fn )\b(?:flip_paused|set_paused)\(")
RUST_PAUSE_CALLERS = {
    "toggle_pause": 1,
    "Java_jp_hatsuboshi_funkotplayer_PlaybackService_onNativeControl": 3,
}
SOURCE_REFERENCE_COUNT = 14
SOURCE_REFERENCE = re.compile(
    r"\\\*\s+(?P<file>PlaybackService\.kt|lib\.rs):(?P<function>\w+)\s+\|\s+(?P<fragment>.+?)\s*$"
)
KOTLIN_FUNCTION = re.compile(
    r"^(?P<indent>\s*)(?:(?:private|internal|override)\s+)*fun\s+(?P<name>\w+)\("
    r"|^(?P<vindent> {4})(?:private\s+)?val\s+(?P<vname>\w+)\s*=.*\{(?:\s*\w+\s*->)?\s*$"
)


def kotlin_bodies(text):
    """Map each function, and each class-level `val x = ... {`, to its text."""
    lines = text.splitlines()
    bodies = {}
    for start, line in enumerate(lines):
        match = KOTLIN_FUNCTION.match(line)
        if match is None:
            continue
        name = match["name"] or match["vname"]
        end = start
        if match["vname"] or line.rstrip().endswith(("{", "(")):
            closing = (match["indent"] if match["name"] else match["vindent"]) + "}"
            while end < len(lines) and lines[end].rstrip() != closing:
                end += 1
            if end == len(lines):
                raise RuntimeError(f"PlaybackService.kt:{start + 1}: cannot find the end of {name}")
        bodies.setdefault(name, []).append("\n".join(lines[start : end + 1]))
    return bodies


def source_bodies(tree):
    return {
        "PlaybackService.kt": kotlin_bodies((tree / KOTLIN).read_text(encoding="utf-8")),
        "lib.rs": phase.function_bodies((tree / RUST).read_text(encoding="utf-8")),
    }


def validate_source_references(tree, expected_count=SOURCE_REFERENCE_COUNT):
    bodies = source_bodies(tree)
    references = 0
    for number, line in enumerate((tree / SPEC).read_text(encoding="utf-8").splitlines(), start=1):
        if re.search(r"\\\* (PlaybackService\.kt|lib\.rs)", line) is None:
            continue
        match = SOURCE_REFERENCE.search(line)
        location = f"AudioFocus.tla:{number}"
        if match is None:
            raise RuntimeError(f"source reference {location} must read 'FILE:<function> | <fragment>'")
        file, function, fragment = match["file"], match["function"], match["fragment"]
        if function not in bodies[file]:
            raise RuntimeError(f"source reference {location} names {function}, which {file} no longer defines")
        if not any(phase.layout_free(fragment) in phase.layout_free(body) for body in bodies[file][function]):
            raise RuntimeError(f"source reference {location} expects {function} to contain {fragment!r}")
        references += 1
    if references != expected_count:
        raise RuntimeError(f"AudioFocus.tla: expected {expected_count} source references but found {references}")
    return references


def validate_writers(tree):
    bodies = source_bodies(tree)
    found = {}
    for label, file, pattern, expected in (
        ("pausedForTransientFocus writers", "PlaybackService.kt", FLAG_WRITE, FLAG_WRITERS),
        ("onNativeControl pause callers", "PlaybackService.kt", PAUSE_CALL, PAUSE_CALLERS),
        ("flip_paused and set_paused callers", "lib.rs", RUST_PAUSE_CALL, RUST_PAUSE_CALLERS),
    ):
        counts = {name: sum(len(pattern.findall(text)) for text in texts) for name, texts in bodies[file].items()}
        found[label] = {name: count for name, count in counts.items() if count}
        if found[label] != expected:
            raise RuntimeError(
                f"{label} changed: expected {expected}, found {found[label]}; audit each against AudioFocus.tla"
            )
    return found


def config_for(cfg, rule, off=None):
    head, separator, tail = cfg.partition("INVARIANTS\n")
    if not separator:
        raise RuntimeError("AudioFocus.cfg has no INVARIANTS section")
    for name in VARIANTS:
        if head.count(f"  {name} = TRUE\n") != 1:
            raise RuntimeError(f"AudioFocus.cfg must set {name} = TRUE once")
    if off:
        head = head.replace(f"  {off} = TRUE\n", f"  {off} = FALSE\n")
    rest = "".join(line for line in tail.splitlines(keepends=True) if not line.startswith("  "))
    return f"{head}{separator}  TypeOK\n  {rule}\n{rest}"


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
    out = args.output or Path(tempfile.mkdtemp(prefix="audio-focus-proof-"))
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
        with tempfile.TemporaryDirectory(prefix="audio-focus-player-") as temporary:
            tree = Path(temporary)
            shared.archive_commit(player_root, revision, tree, "player")
            validate_source_references(tree)
            summary["writers"] = validate_writers(tree)
            summary["sources"] = {name: shared.sha256(tree / name) for name in PLAYER_SOURCES}
            jar = args.jar.resolve(strict=True)
            if shared.sha256(jar) != shared.TLC_SHA256:
                raise RuntimeError("TLC jar does not match the fixed hash")
            java_version = subprocess.check_output(
                [args.java, "-version"], stderr=subprocess.STDOUT, text=True
            )
            if re.search(r'version "25[."]', java_version) is None:
                raise RuntimeError("Java 25 is required")
            summary["tools"] = {
                "tlc": "1.7.4",
                "jar_sha256": shared.TLC_SHA256,
                "java": java_version.splitlines()[0],
            }
            cfg = (tree / CONFIG).read_text()
            summary["rules"] = {}
            for rule in RULES:
                violation = f"Invariant {rule} is violated" if rule in FINDINGS else None
                summary["rules"][rule] = shared.run_tlc(
                    tree, out, args.java, jar, rule, config_for(cfg, rule), started, violation, spec=SPEC
                )
            summary["variants"] = {}
            for name, rule in VARIANTS.items():
                summary["variants"][name] = shared.run_tlc(
                    tree, out, args.java, jar, f"without-{name}", config_for(cfg, rule, off=name),
                    started, f"Invariant {rule} is violated", spec=SPEC,
                )
            summary["findings"] = list(FINDINGS)
            summary["status"] = "KNOWN_FINDINGS" if FINDINGS else "PASS"
    except (
        OSError,
        RuntimeError,
        ValueError,
        subprocess.CalledProcessError,
        tarfile.TarError,
    ) as error:
        summary["error"] = str(error)
    summary["wall_seconds"] = round(time.monotonic() - started, 3)
    summary_path.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return 0 if summary["status"] in ("PASS", "KNOWN_FINDINGS") else 1


if __name__ == "__main__":
    sys.exit(main())

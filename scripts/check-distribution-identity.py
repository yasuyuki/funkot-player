#!/usr/bin/env python3
"""Cross-check distribution identity files against packaging/distribution-identity.json.

usage: check-distribution-identity.py [repo-root]

Reads source files only. Needs no signing keys, SDK, or packed artifacts.
"""
from __future__ import annotations

import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

APPX_NS = {
    "m": "http://schemas.microsoft.com/appx/manifest/foundation/windows10",
    "rescap": "http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities",
}
ANDROID_NS = {"android": "http://schemas.android.com/apk/res/android"}


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def load_manifest(root: Path) -> dict:
    path = root / "packaging" / "distribution-identity.json"
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        fail(f"cannot read {path}: {error}")


def local_name(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def check_android(root: Path, spec: dict) -> None:
    android = spec["android"]
    tauri = json.loads((root / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))
    identifier = tauri.get("identifier")
    if identifier != android["tauriIdentifier"]:
        fail(
            f"src-tauri/tauri.conf.json identifier is {identifier!r}, "
            f"expected {android['tauriIdentifier']!r}"
        )

    gradle = (root / "src-tauri" / "gen" / "android" / "app" / "build.gradle.kts").read_text(
        encoding="utf-8"
    )
    app_id = re.search(r'applicationId\s*=\s*"([^"]+)"', gradle)
    namespace = re.search(r'namespace\s*=\s*"([^"]+)"', gradle)
    if not app_id or app_id.group(1) != android["applicationId"]:
        got = app_id.group(1) if app_id else "missing"
        fail(f"build.gradle.kts applicationId is {got!r}, expected {android['applicationId']!r}")
    if not namespace or namespace.group(1) != android["namespace"]:
        got = namespace.group(1) if namespace else "missing"
        fail(f"build.gradle.kts namespace is {got!r}, expected {android['namespace']!r}")

    manifest_path = (
        root / "src-tauri" / "gen" / "android" / "app" / "src" / "main" / "AndroidManifest.xml"
    )
    tree = ET.parse(manifest_path)
    xml_root = tree.getroot()
    permissions = {
        node.get(f"{{{ANDROID_NS['android']}}}name")
        for node in xml_root.findall("uses-permission")
    }
    missing = [name for name in android["permissions"] if name not in permissions]
    if missing:
        fail(f"{manifest_path.name} is missing permissions: {', '.join(missing)}")

    service = None
    for node in xml_root.findall("application/service"):
        name = node.get(f"{{{ANDROID_NS['android']}}}name")
        if name in {".PlaybackService", "jp.hatsuboshi.funkotplayer.PlaybackService"}:
            service = node
            break
    if service is None:
        fail(f"{manifest_path.name} has no PlaybackService")
    service_type = service.get(f"{{{ANDROID_NS['android']}}}foregroundServiceType")
    if service_type != android["foregroundServiceType"]:
        fail(
            f"PlaybackService foregroundServiceType is {service_type!r}, "
            f"expected {android['foregroundServiceType']!r}"
        )


def check_windows_source(root: Path, spec: dict) -> None:
    msix = spec["windows"]["msix"]
    path = root / "packaging" / "msix" / "Package.appxmanifest"
    check_appx_manifest(path.read_text(encoding="utf-8"), msix, str(path))


def check_appx_manifest(xml_text: str, msix: dict, label: str) -> None:
    tree = ET.fromstring(xml_text)
    identity = None
    publisher_display = None
    min_version = None
    executable = None
    run_full_trust = False
    for node in tree.iter():
        name = local_name(node.tag)
        if name == "Identity":
            identity = node
        elif name == "PublisherDisplayName":
            publisher_display = (node.text or "").strip()
        elif name == "TargetDeviceFamily":
            min_version = node.get("MinVersion")
        elif name == "Application":
            executable = node.get("Executable")
        elif name == "Capability" and node.get("Name") == "runFullTrust":
            run_full_trust = True
    if identity is None:
        fail(f"{label} has no Identity element")
    if identity.get("Name") != msix["name"]:
        fail(f"{label} Identity Name is {identity.get('Name')!r}, expected {msix['name']!r}")
    if identity.get("Publisher") != msix["publisher"]:
        fail(
            f"{label} Identity Publisher is {identity.get('Publisher')!r}, "
            f"expected {msix['publisher']!r}"
        )
    if publisher_display != msix["publisherDisplayName"]:
        fail(
            f"{label} PublisherDisplayName is {publisher_display!r}, "
            f"expected {msix['publisherDisplayName']!r}"
        )
    if bool(msix["runFullTrust"]) and not run_full_trust:
        fail(f"{label} is missing runFullTrust")
    if min_version != msix["minVersion"]:
        fail(f"{label} MinVersion is {min_version!r}, expected {msix['minVersion']!r}")
    if executable != msix["executable"]:
        fail(f"{label} Executable is {executable!r}, expected {msix['executable']!r}")


def rust_exports(source: str) -> set[str]:
    return set(re.findall(r'\bpub extern "C" fn (Java_[A-Za-z0-9_]+)(?:<[^>]+>)?\s*\(', source))


def kotlin_externals(source: str) -> set[str]:
    return set(re.findall(r"\bexternal fun ([A-Za-z0-9_]+)\s*\(", source))


def kotlin_control_codes(source: str) -> dict[str, int]:
    return {
        name: int(value)
        for name, value in re.findall(
            r"private const val CONTROL_([A-Z_]+)\s*=\s*([0-9]+)", source
        )
    }


def rust_phases(source: str) -> dict[str, int]:
    block = re.search(r"enum Phase \{([^}]+)\}", source)
    if not block:
        fail("player-core/src/control_core.rs has no Phase enum")
    phases = {}
    for name, value in re.findall(r"([A-Za-z]+)\s*=\s*([0-9]+)", block.group(1)):
        phases[name] = int(value)
    return phases


def check_jni(root: Path, spec: dict) -> None:
    jni = spec["jni"]
    lib = (root / "src-tauri" / "src" / "lib.rs").read_text(encoding="utf-8")
    kotlin = (
        root
        / "src-tauri"
        / "gen"
        / "android"
        / "app"
        / "src"
        / "main"
        / "java"
        / "jp"
        / "hatsuboshi"
        / "funkotplayer"
        / "PlaybackService.kt"
    ).read_text(encoding="utf-8")

    expected_exports = set(jni["exports"])
    got_exports = rust_exports(lib)
    if got_exports != expected_exports:
        fail(
            "Rust JNI exports disagree with the identity manifest: "
            f"missing {sorted(expected_exports - got_exports)}, "
            f"extra {sorted(got_exports - expected_exports)}"
        )

    expected_kotlin = set(jni["kotlinExternals"])
    got_kotlin = kotlin_externals(kotlin)
    if got_kotlin != expected_kotlin:
        fail(
            "Kotlin JNI externals disagree with the identity manifest: "
            f"missing {sorted(expected_kotlin - got_kotlin)}, "
            f"extra {sorted(got_kotlin - expected_kotlin)}"
        )

    prefix = "Java_" + jni["class"].replace(".", "_") + "_"
    mapped = {prefix + name for name in expected_kotlin}
    if mapped != expected_exports:
        fail("identity manifest Kotlin names do not map onto the Rust JNI export names")

    got_codes = kotlin_control_codes(kotlin)
    if got_codes != jni["controlCodes"]:
        fail(f"Kotlin CONTROL_* codes are {got_codes}, expected {jni['controlCodes']}")

    focus_codes = {
        re.sub(r"(?<!^)(?=[A-Z])", "_", event).upper(): int(code)
        for code, event in re.findall(r"^\s*(\d+) => Some\(([A-Z][a-zA-Z]+)\),", lib, re.M)
    }
    if focus_codes != {name: code for name, code in got_codes.items() if code >= 6}:
        fail(f"Rust focus events disagree with Kotlin: {focus_codes}")
    rust_codes = set(focus_codes.values())
    if re.search(r"\baction == 3\b", lib):
        rust_codes.add(3)
    start = lib.find("match action {", lib.index("fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_onNativeControl"))
    if start < 0:
        fail("src-tauri/src/lib.rs onNativeControl has no match action block")
    body = lib[start : start + 1200]
    for arm in re.findall(r"^\s*([0-9]+(?:\s*\|\s*[0-9]+)*)\s*=>", body, re.M):
        rust_codes.update(int(part.strip()) for part in arm.split("|"))
    expected_codes = set(jni["controlCodes"].values())
    # QUERY (2) is the fall-through arm (`_ => {}`) and is not listed as a literal.
    if 2 in expected_codes:
        rust_codes.add(2)
    if rust_codes != expected_codes:
        fail(f"Rust control codes are {sorted(rust_codes)}, expected {sorted(expected_codes)}")

    bits = jni["phaseBits"]
    if bits["pausedBit"] != 0 or bits["phaseShift"] != 1:
        fail("identity manifest phaseBits must keep paused in bit 0 and phase shifted by 1")
    if "((phase as i32) << 1) | (paused as i32)" not in lib:
        fail("pack_native_control_state no longer packs paused in bit 0 and phase in bits 1..")
    if (bits["phaseMask"] != 7 or bits["observeBit"] != 4
            or "((observe as i32) << 4)" not in lib
            or "PHASE_MASK = 7" not in kotlin or "OBSERVE_BIT = 4" not in kotlin
            or "(packed and (1 shl OBSERVE_BIT))" not in kotlin):
        fail("Playback observation must use bit 4 above the three phase bits")
    if "(packed ushr 1) and PHASE_MASK" not in kotlin:
        fail("PlaybackService.kt no longer unpacks phase with packed ushr 1")
    if "(onNativeControl(CONTROL_QUERY) and 1)" not in kotlin and "and 1" not in kotlin:
        fail("PlaybackService.kt no longer reads the paused bit with and 1")

    got_phases = rust_phases((root / "player-core/src/control_core.rs").read_text(encoding="utf-8"))
    if got_phases != bits["phases"]:
        fail(f"Rust Phase discriminants are {got_phases}, expected {bits['phases']}")
    disconnected = re.search(r"PHASE_DISCONNECTED\s*=\s*([0-9]+)", kotlin)
    if not disconnected or int(disconnected.group(1)) != bits["phases"]["Disconnected"]:
        got = disconnected.group(1) if disconnected else "missing"
        fail(
            f"Kotlin PHASE_DISCONNECTED is {got}, "
            f"expected {bits['phases']['Disconnected']}"
        )


def main() -> None:
    root = Path(sys.argv[1]).resolve() if len(sys.argv) == 2 else Path(__file__).resolve().parents[1]
    spec = load_manifest(root)
    check_android(root, spec)
    check_windows_source(root, spec)
    check_jni(root, spec)
    print("distribution identity: OK")


if __name__ == "__main__":
    main()

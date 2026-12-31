#!/usr/bin/env python3
"""Check a packed MSIX AppxManifest.xml against packaging/distribution-identity.json.

usage: check-msix-identity.py <msix> [repo-root]
"""
from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import sys
import zipfile

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location(
    "check_distribution_identity", HERE / "check-distribution-identity.py"
)
identity = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(identity)


def main() -> None:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    msix = Path(sys.argv[1])
    root = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else HERE.parent
    spec = json.loads((root / "packaging" / "distribution-identity.json").read_text(encoding="utf-8"))
    try:
        with zipfile.ZipFile(msix) as archive:
            xml_text = archive.read("AppxManifest.xml").decode("utf-8")
    except (OSError, KeyError, zipfile.BadZipFile) as error:
        identity.fail(f"cannot read AppxManifest.xml from {msix}: {error}")
    identity.check_appx_manifest(xml_text, spec["windows"]["msix"], f"{msix.name}:AppxManifest.xml")
    print(f"{msix.name}: packed AppxManifest identity OK")


if __name__ == "__main__":
    main()

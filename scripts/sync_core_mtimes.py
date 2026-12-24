"""Keep funkot-core out of the rebuild when a restored Cargo output was built from it.

usage: python sync_core_mtimes.py CORE_DIR CARGO_TARGET

Cargo compares modification times, and a fresh checkout makes every file look new. Each
funkot-core build in the output records the commit it was built from. When all of them name
the checked-out commit, the whole checkout, .git included because funkot-core/build.rs
watches it, takes the commit's time. Otherwise it keeps its new times and Cargo rebuilds:
a commit made before the output was built would look unchanged.
"""
import os
from pathlib import Path
import re
import subprocess
import sys


def built_revisions(target):
    return {
        revision
        for output in Path(target).glob("**/build/funkot-core/*/run/stdout")
        for revision in re.findall(
            r"^cargo:rustc-env=FUNKOT_REPLAY_BUILD_REVISION=(.*)$",
            output.read_text(encoding="utf-8"),
            re.MULTILINE,
        )
    }


def main():
    core, target = sys.argv[1:]
    git = ["git", "-C", core]
    head, time = subprocess.check_output(
        [*git, "show", "-s", "--format=%H %ct", "HEAD"], text=True
    ).split()
    built = built_revisions(target)
    if built != {head}:
        print(f"funkot-core rebuilds: checked out {head}, built {sorted(built)}")
        return
    for directory, _, files in os.walk(core):
        for path in [directory, *(os.path.join(directory, name) for name in files)]:
            if not os.path.islink(path):
                os.utime(path, (int(time), int(time)))
    print(f"funkot-core {head} is already built")


if __name__ == "__main__":
    main()

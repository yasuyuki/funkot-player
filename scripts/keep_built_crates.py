"""Keep funkot-core and funkot-shell out of the rebuild when a restored Cargo output has them.

usage: python keep_built_crates.py CORE_DIR CARGO_TARGET

Cargo compares modification times, and a fresh checkout makes every file look new. Each build
of these crates records the Git object it was built from. When all of them in the output name
the checked-out object, its files take an old time; for the core that includes .git, which
funkot-core/build.rs watches. Otherwise they keep their new times and Cargo rebuilds: a
commit made before the output was built would look unchanged.
"""
import os
from pathlib import Path
import re
import subprocess
import sys

OLD = 946684800  # 2000-01-01
PLAYER = Path(__file__).resolve().parent.parent


def recorded(target, crate, variable):
    return {
        value
        for output in Path(target).glob(f"**/build/{crate}/*/run/stdout")
        for value in re.findall(
            rf"^cargo:rustc-env={variable}=(.*)$", output.read_text(encoding="utf-8"), re.MULTILINE
        )
    }


def keep(target, crate, variable, repository, revision, files):
    checked_out = subprocess.check_output(
        ["git", "-C", repository, "rev-parse", revision], text=True
    ).strip()
    built = recorded(target, crate, variable)
    if built != {checked_out}:
        print(f"{crate} rebuilds: checked out {checked_out}, built {sorted(built)}")
        return
    for directory, _, names in os.walk(files):
        for path in [directory, *(os.path.join(directory, name) for name in names)]:
            if not os.path.islink(path):
                os.utime(path, (OLD, OLD))
    print(f"{crate} {checked_out} is already built")


def main():
    core, target = sys.argv[1:]
    keep(target, "funkot-core", "FUNKOT_REPLAY_BUILD_REVISION", core, "HEAD", core)
    keep(target, "funkot-shell", "FUNKOT_SHELL_TREE", PLAYER, "HEAD:shell", PLAYER / "shell")


if __name__ == "__main__":
    main()

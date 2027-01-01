"""Run the pinned TLC 1.7.4 on a small model, on any operating system."""

import hashlib
import os
import re
import shutil
import subprocess
import tempfile
import urllib.request
from dataclasses import dataclass
from pathlib import Path

from sut import SetupError

SHA256 = "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88"
URL = "https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar"
VIOLATED = 12  # TLC's exit status for a broken invariant
TIMEOUT = 300


def default_jar():
    """The jar that --setup downloads, or else the one named by TLA2TOOLS."""
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    jar = cache / "funkot-verification" / "tla2tools-1.7.4.jar"
    installed = os.environ.get("TLA2TOOLS")
    return Path(installed) if installed and not jar.exists() else jar


def _is_pinned(path):
    return hashlib.sha256(path.read_bytes()).hexdigest() == SHA256


def setup(jar):
    """Download the jar unless it is there, and check its hash."""
    if not jar.exists():
        jar.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=jar.parent) as directory:
            download = Path(directory) / jar.name
            with urllib.request.urlopen(URL, timeout=60) as response, download.open("wb") as file:
                shutil.copyfileobj(response, file)
            if not _is_pinned(download):
                raise SetupError("the downloaded TLC jar does not match the pinned hash")
            download.replace(jar)
    return Tlc(jar)


@dataclass
class Result:
    violated: str  # The name of the broken invariant, or None after a complete check.
    log: str


class Tlc:
    def __init__(self, jar, java="java"):
        self.jar = Path(jar).resolve()
        self.java = java
        try:
            pinned = _is_pinned(self.jar)
        except OSError as error:
            raise SetupError(f"no TLC jar: {error}. Run trace_validation.py --setup") from error
        if not pinned:
            raise SetupError(f"{self.jar} is not the pinned TLC 1.7.4")

    def check(self, module, files, config):
        """Check a module, given its files as paths or as (name, text). Raise when TLC cannot."""
        # Concurrent runs must not share the directory where TLC unpacks its modules.
        with tempfile.TemporaryDirectory(prefix="tlc-") as directory:
            root = Path(directory)
            (root / "tmp").mkdir()
            for file in files:
                name, text = file if isinstance(file, tuple) else (file.name, file.read_text("utf-8"))
                (root / name).write_text(text, encoding="utf-8", newline="\n")
            (root / f"{module}.cfg").write_text(config, encoding="utf-8", newline="\n")
            command = [
                self.java, "-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1",
                f"-Djava.io.tmpdir={root / 'tmp'}", "-cp", str(self.jar), "tlc2.TLC",
                "-workers", "1", "-metadir", str(root / "states"),
                "-config", f"{module}.cfg", f"{module}.tla",
            ]
            try:
                # subprocess.run kills the JVM at the timeout. TLC starts no process of its own.
                done = subprocess.run(
                    command, cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT, timeout=TIMEOUT,
                )
            except subprocess.TimeoutExpired as error:
                raise SetupError(f"TLC did not finish {module} in {TIMEOUT} s") from error
            except OSError as error:
                raise SetupError(f"cannot start {self.java}: {error}") from error
        log = done.stdout.decode("utf-8", "replace")
        violation = re.search(r"Invariant (\w+) is violated", log)
        if done.returncode == VIOLATED and violation:
            return Result(violation[1], log)
        if (done.returncode == 0 and "No error has been found." in log
                and ", 0 states left on queue." in log):
            return Result(None, log)
        raise SetupError(f"TLC failed on {module} with exit status {done.returncode}:\n{log}")

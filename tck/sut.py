"""Run an implementation under test (SUT) in isolation and speak the wire protocol to it."""

import hashlib
import json
import os
import queue
import shlex
import shutil
import subprocess
import tempfile
import threading
import time
from contextlib import contextmanager
from pathlib import Path

from json_schema import Schema, ValidationError, parse

WIRE_VERSION = 1
SPEC_EDITION = "1.1.0"
WORKDIR_ENV = "FUNKOT_TCK_WORKDIR"
WIRE = Schema.load("tck-wire")


class ConformanceFailure(Exception):
    """The SUT broke the specification. An xfail entry can expect this."""

    diagnostics = ""  # What the SUT wrote to stderr.


class IsolationFailure(Exception):
    """The run changed the checkout or left its directory in use. No xfail entry covers this."""


class SetupError(Exception):
    """The harness could not run the test at all."""


def split_command(text):
    """Split a command line. On Windows a backslash is part of a path, not an escape."""
    lexer = shlex.shlex(text, posix=True, punctuation_chars=False)
    lexer.whitespace_split = True
    lexer.commenters = ""
    if os.name == "nt":
        lexer.escape = ""
    try:
        argv = list(lexer)
    except ValueError as error:
        raise SetupError(f"--sut: {error}") from error
    if not argv:
        raise SetupError("--sut is empty")
    # The SUT starts in its own directory, so a relative program path must be resolved here.
    program = argv[0]
    if os.path.dirname(program):
        program = os.path.abspath(program)
    resolved = shutil.which(program)
    if resolved is None:
        raise SetupError(f"--sut: cannot run {argv[0]!r}")
    return [os.path.abspath(resolved), *argv[1:]]


class Checkout:
    """Detects changes to HEAD, the index and the files that Git does not ignore.

    For an ignored file or directory it detects only that one appeared or disappeared.
    """

    def __init__(self, root):
        self.root = Path(root).resolve()
        if not self.root.is_dir():
            raise SetupError(f"--repo-root: {self.root} is not a directory")
        # Decide without Git, so that a Git failure in a checkout cannot skip the check.
        self.is_git = any((path / ".git").exists() for path in (self.root, *self.root.parents))
        if self.is_git:
            top = self._git("rev-parse", "--show-toplevel").decode("utf-8").rstrip("\r\n")
            self.root = Path(top)

    def _git(self, *arguments):
        environment = {**os.environ, "GIT_OPTIONAL_LOCKS": "0"}
        command = ["git", "-C", str(self.root), *arguments]
        try:
            result = subprocess.run(
                command, env=environment, stdin=subprocess.DEVNULL, capture_output=True
            )
        except OSError as error:
            raise SetupError(f"cannot run git: {error}") from error
        if result.returncode != 0:
            detail = result.stderr.decode("utf-8", "replace").strip()
            raise SetupError(f"git {arguments[0]} failed in {self.root}: {detail}")
        return result.stdout

    def snapshot(self):
        """Map HEAD, and each path that differs from it, to its state in the index and on disk."""
        if not self.is_git:
            return {}
        status = self._git(
            "status", "--porcelain=v2", "--branch", "-z", "--no-renames",
            "--untracked-files=all", "--ignored=matching",
        )
        state = {}
        for record in filter(None, status.split(b"\0")):
            kind = record[:1]
            if kind == b"#":
                key, value = record[2:].split(b" ", 1)
                if key in (b"branch.oid", b"branch.head"):
                    state[f"# {key.decode()}"] = value
                continue
            # Fields before the path: type, status, modes and object IDs in HEAD and the index.
            fields = record.split(b" ", {b"1": 8, b"u": 10}.get(kind, 1))
            name = os.fsdecode(fields.pop())
            state[name] = (fields, None if kind == b"!" else self._digest(name))
        return state

    def changes(self, before):
        """Name what differs between an earlier snapshot and now."""
        after = self.snapshot()
        return sorted(
            name for name in before.keys() | after.keys() if before.get(name) != after.get(name)
        )

    def _digest(self, name):
        path = self.root / name
        try:
            if path.is_symlink():
                return os.readlink(path)
            if not path.is_file():
                return None
            return hashlib.sha256(path.read_bytes()).hexdigest()
        except OSError as error:
            raise SetupError(f"cannot read {name} in the checkout: {error}") from error


class Sut:
    """One SUT process. Every line in either direction is checked against the wire schema."""

    def __init__(self, process, stderr, timeout):
        self.process = process
        self.stderr = stderr
        self.timeout = timeout
        self.events = []
        self.declaration = None  # The res to an accepted handshake.
        self.next_id = 1
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        try:
            for line in self.process.stdout:
                self.lines.put(line)
        except (OSError, ValueError):
            pass  # The harness closed the pipe.
        self.lines.put(None)

    def request(self, op, **members):
        """Send one req and return its res, after any events before it."""
        self.events.clear()
        message = {"type": "req", "id": str(self.next_id), "op": op, **members}
        self.next_id += 1
        WIRE.validate(message, "req")
        try:
            self.process.stdin.write(json.dumps(message).encode("utf-8") + b"\n")
            self.process.stdin.flush()
        except OSError as error:
            raise ConformanceFailure(f"the SUT stopped reading before {op}: {error}") from error
        deadline = time.monotonic() + self.timeout
        while True:
            line = self._line(deadline, f"the res to {op}")
            if line is None:
                raise ConformanceFailure(f"the SUT closed stdout before the res to {op}")
            reply = self._decode(line)
            if reply["type"] == "event":
                self.events.append(reply)
                continue
            if reply["id"] != message["id"]:
                raise ConformanceFailure(
                    f"the res to {op} has id {reply['id']!r}, not {message['id']!r}"
                )
            return reply

    def expect_exit(self):
        """Require end of output and exit status 0."""
        deadline = time.monotonic() + self.timeout
        line = self._line(deadline, "the end of stdout")
        if line is not None:
            raise ConformanceFailure(f"output after shutdown: {line!r}")
        try:
            status = self.process.wait(max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired as error:
            raise ConformanceFailure("the SUT did not exit after shutdown") from error
        if status != 0:
            raise ConformanceFailure(f"exit status {status} after shutdown")

    def _line(self, deadline, awaited):
        try:
            return self.lines.get(timeout=max(0, deadline - time.monotonic()))
        except queue.Empty as error:
            raise ConformanceFailure(f"no answer in {self.timeout:g} s, waiting for {awaited}") from error

    def _decode(self, line):
        if not line.endswith(b"\n"):
            raise ConformanceFailure(f"stdout ends inside a line: {line!r}")
        try:
            message = parse(line.decode("utf-8"))
            WIRE.validate(message)
            if message["type"] == "req":
                raise ValidationError("$.type: a SUT does not send req")
        except ValueError as error:
            raise ConformanceFailure(f"invalid message {line!r}: {error}") from error
        return message

    def close(self):
        """End the process, whatever state it is in."""
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        for pipe in (self.process.stdin, self.process.stdout):
            try:
                pipe.close()
            except OSError:
                pass  # The SUT closed its end first.

    def diagnostics(self):
        self.stderr.seek(0)
        return self.stderr.read()[-4000:].decode("utf-8", "replace").strip()


@contextmanager
def isolated_sut(argv, checkout, timeout):
    """Start the SUT in a new empty directory, then clean up and compare the checkout.

    An isolation failure replaces a failure of the test itself, so xfail cannot hide it.
    """
    before = checkout.snapshot()
    directory = tempfile.TemporaryDirectory(prefix="funkot-tck-")
    try:
        with tempfile.TemporaryFile() as stderr:
            try:
                process = subprocess.Popen(
                    argv,
                    cwd=directory.name,
                    env={**os.environ, WORKDIR_ENV: directory.name},
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=stderr,
                )
            except OSError as error:
                raise SetupError(f"--sut: cannot start {argv[0]!r}: {error}") from error
            sut = Sut(process, stderr, timeout)
            try:
                yield sut
            except ConformanceFailure as failure:
                sut.close()
                failure.diagnostics = sut.diagnostics()
                raise
            finally:
                sut.close()
    finally:
        try:
            directory.cleanup()
        except OSError as error:
            raise IsolationFailure(f"the SUT left its directory in use: {error}") from error
        if changes := checkout.changes(before):
            raise IsolationFailure(f"the run changed the checkout: {', '.join(changes)}")

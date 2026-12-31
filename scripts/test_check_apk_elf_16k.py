#!/usr/bin/env python3
"""Unit tests for check-apk-elf-16k.py."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile

SOURCE = Path(__file__).with_name("check-apk-elf-16k.py")
SPEC = importlib.util.spec_from_file_location("check_apk_elf_16k", SOURCE)
mod = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(mod)


def elf64(p_align: int) -> bytes:
    ehsize = 64
    phentsize = 56
    data = bytearray(ehsize + phentsize)
    data[0:4] = b"\x7fELF"
    data[4] = 2  # ELFCLASS64
    data[5] = 1  # little endian
    data[6] = 1
    struct.pack_into("<H", data, 16, 3)  # ET_DYN
    struct.pack_into("<H", data, 18, 183)  # EM_AARCH64
    struct.pack_into("<I", data, 20, 1)
    struct.pack_into("<Q", data, 32, ehsize)  # e_phoff
    struct.pack_into("<H", data, 52, ehsize)
    struct.pack_into("<H", data, 54, phentsize)
    struct.pack_into("<H", data, 56, 1)  # e_phnum
    ph = ehsize
    struct.pack_into("<I", data, ph, 1)  # PT_LOAD
    struct.pack_into("<I", data, ph + 4, 5)  # PF_R | PF_X
    struct.pack_into("<Q", data, ph + 48, p_align)
    return bytes(data)


def write_apk(path: Path, entries: dict[str, bytes]) -> None:
    with zipfile.ZipFile(path, "w") as archive:
        for name, payload in entries.items():
            archive.writestr(name, payload)


class ApkElf16kTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_check(self, apk: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SOURCE), str(apk)],
            check=False,
            capture_output=True,
            text=True,
        )

    def test_aligned_arm64_and_x86_64_pass(self) -> None:
        apk = self.root / "ok.apk"
        write_apk(
            apk,
            {
                "lib/arm64-v8a/libfunkot.so": elf64(16384),
                "lib/x86_64/libfunkot.so": elf64(16384),
                "lib/armeabi-v7a/libfunkot.so": b"ignored-32-bit",
            },
        )
        result = self.run_check(apk)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("16 KB aligned", result.stdout)

    def test_4k_align_fails(self) -> None:
        apk = self.root / "bad.apk"
        write_apk(apk, {"lib/arm64-v8a/libfunkot.so": elf64(4096)})
        result = self.run_check(apk)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("below 16 KB", result.stderr)

    def test_missing_64bit_libs_fail(self) -> None:
        apk = self.root / "empty.apk"
        write_apk(apk, {"classes.dex": b"dex"})
        result = self.run_check(apk)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no arm64-v8a or x86_64", result.stderr)

    def test_non_zip_fails(self) -> None:
        apk = self.root / "dummy.apk"
        apk.write_bytes(b"")
        result = self.run_check(apk)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not a zip/APK", result.stderr)

    def test_parser_reads_p_align(self) -> None:
        self.assertEqual(mod.elf_load_alignments(elf64(16384), "lib.so"), [16384])


if __name__ == "__main__":
    unittest.main()

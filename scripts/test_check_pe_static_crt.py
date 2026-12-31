#!/usr/bin/env python3
"""Unit tests for check-pe-static-crt.py."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

SOURCE = Path(__file__).with_name("check-pe-static-crt.py")
SPEC = importlib.util.spec_from_file_location("check_pe_static_crt", SOURCE)
mod = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(mod)


def pe32_plus_with_imports(dll_names: list[str]) -> bytes:
    """Build a tiny PE32+ whose import directory names the given DLLs."""
    dos = bytearray(64)
    dos[0:2] = b"MZ"
    pe_off = 64
    struct.pack_into("<I", dos, 0x3C, pe_off)

    optional_size = 240
    coff = struct.pack(
        "<HHIIIHH",
        0x8664,  # machine
        1,  # sections
        0,
        0,
        0,
        optional_size,
        0x22,
    )
    optional = bytearray(optional_size)
    struct.pack_into("<H", optional, 0, 0x20B)  # PE32+
    struct.pack_into("<I", optional, 16, 0x1000)  # entry
    struct.pack_into("<Q", optional, 24, 0x140000000)  # image base
    struct.pack_into("<I", optional, 32, 0x1000)  # section alignment
    struct.pack_into("<I", optional, 36, 0x200)  # file alignment
    struct.pack_into("<I", optional, 56, 0x2000)  # size of image
    struct.pack_into("<I", optional, 60, 0x200)  # size of headers
    struct.pack_into("<H", optional, 68, 3)  # subsystem console
    struct.pack_into("<I", optional, 108, 16)  # number of RVA and sizes

    section = bytearray(40)
    section[0:6] = b".idata"
    struct.pack_into("<I", section, 8, 0x400)  # virtual size
    struct.pack_into("<I", section, 12, 0x1000)  # virtual address
    struct.pack_into("<I", section, 16, 0x400)  # raw size
    struct.pack_into("<I", section, 20, 0x200)  # raw pointer

    idata = bytearray(0x400)
    names_off = 20 * (len(dll_names) + 1)
    cursor = names_off
    for index, name in enumerate(dll_names):
        descriptor = index * 20
        name_rva = 0x1000 + cursor
        struct.pack_into("<I", idata, descriptor + 12, name_rva)
        struct.pack_into("<I", idata, descriptor + 16, 0x1000)  # dummy thunk
        encoded = name.encode("ascii") + b"\0"
        idata[cursor : cursor + len(encoded)] = encoded
        cursor += len(encoded)

    import_rva = 0x1000
    import_size = 20 * (len(dll_names) + 1)
    struct.pack_into("<I", optional, 112 + 8, import_rva)
    struct.pack_into("<I", optional, 112 + 12, import_size)

    headers = bytes(dos) + b"PE\0\0" + coff + bytes(optional) + bytes(section)
    headers = headers.ljust(0x200, b"\0")
    return headers + bytes(idata)


class PeStaticCrtTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_check(self, path: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SOURCE), str(path)],
            check=False,
            capture_output=True,
            text=True,
        )

    def test_kernel32_only_passes(self) -> None:
        path = self.root / "ok.exe"
        path.write_bytes(pe32_plus_with_imports(["KERNEL32.dll"]))
        result = self.run_check(path)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("static CRT OK", result.stdout)
        self.assertEqual(mod.pe_imported_dlls(path.read_bytes(), "ok.exe"), ["KERNEL32.dll"])

    def test_vcruntime_fails(self) -> None:
        path = self.root / "bad.exe"
        path.write_bytes(pe32_plus_with_imports(["KERNEL32.dll", "VCRUNTIME140.dll"]))
        result = self.run_check(path)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("VCRUNTIME140.dll", result.stderr)

    def test_msvcp_fails(self) -> None:
        path = self.root / "msvcp.exe"
        path.write_bytes(pe32_plus_with_imports(["MSVCP140.dll"]))
        result = self.run_check(path)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("MSVCP140.dll", result.stderr)

    def test_non_pe_fails(self) -> None:
        path = self.root / "not.exe"
        path.write_bytes(b"not a pe")
        result = self.run_check(path)
        self.assertNotEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()

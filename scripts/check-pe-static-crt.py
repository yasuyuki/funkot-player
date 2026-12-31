#!/usr/bin/env python3
"""Fail if a Windows PE imports the external Visual C++ runtime.

usage: check-pe-static-crt.py <exe-or-dll>

Pure Python 3 stdlib PE import parser. Looks for VCRUNTIME*.dll and MSVCP*.dll.
"""
from __future__ import annotations

from pathlib import Path
import struct
import sys

FORBIDDEN_PREFIXES = ("vcruntime", "msvcp")


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def u16(data: bytes, offset: int) -> int:
    return struct.unpack_from("<H", data, offset)[0]


def u32(data: bytes, offset: int) -> int:
    return struct.unpack_from("<I", data, offset)[0]


def rva_to_offset(sections: list[tuple[int, int, int, int]], rva: int) -> int:
    for virtual_address, virtual_size, raw_ptr, raw_size in sections:
        size = max(virtual_size, raw_size)
        if virtual_address <= rva < virtual_address + size:
            return raw_ptr + (rva - virtual_address)
    fail(f"RVA 0x{rva:x} is not in any PE section")


def pe_imported_dlls(data: bytes, label: str) -> list[str]:
    if len(data) < 64 or data[:2] != b"MZ":
        fail(f"{label} is not a PE file")
    pe_off = u32(data, 0x3C)
    if pe_off + 24 > len(data) or data[pe_off : pe_off + 4] != b"PE\0\0":
        fail(f"{label} has no PE signature")
    coff = pe_off + 4
    section_count = u16(data, coff + 2)
    optional_size = u16(data, coff + 16)
    optional = coff + 20
    if optional + optional_size > len(data):
        fail(f"{label} optional header is truncated")
    magic = u16(data, optional)
    if magic == 0x20B:
        directory_off = optional + 112
    elif magic == 0x10B:
        directory_off = optional + 96
    else:
        fail(f"{label} has unknown optional-header magic 0x{magic:x}")
    if directory_off + 16 > optional + optional_size:
        fail(f"{label} has no import data directory")
    import_rva = u32(data, directory_off + 8)
    import_size = u32(data, directory_off + 12)
    section_table = optional + optional_size
    sections = []
    for index in range(section_count):
        entry = section_table + index * 40
        if entry + 40 > len(data):
            fail(f"{label} section table is truncated")
        virtual_size = u32(data, entry + 8)
        virtual_address = u32(data, entry + 12)
        raw_size = u32(data, entry + 16)
        raw_ptr = u32(data, entry + 20)
        sections.append((virtual_address, virtual_size, raw_ptr, raw_size))
    if import_rva == 0 or import_size == 0:
        return []
    names = []
    descriptor = rva_to_offset(sections, import_rva)
    while True:
        if descriptor + 20 > len(data):
            fail(f"{label} import descriptor table is truncated")
        name_rva = u32(data, descriptor + 12)
        first_thunk = u32(data, descriptor + 16)
        if name_rva == 0 and first_thunk == 0:
            break
        name_off = rva_to_offset(sections, name_rva)
        end = data.find(b"\0", name_off)
        if end < 0:
            fail(f"{label} import name is unterminated")
        names.append(data[name_off:end].decode("ascii", errors="replace"))
        descriptor += 20
    return names


def check_pe(path: Path) -> None:
    names = pe_imported_dlls(path.read_bytes(), str(path))
    bad = [
        name
        for name in names
        if name.lower().startswith(FORBIDDEN_PREFIXES)
    ]
    if bad:
        fail(f"{path.name} imports external CRT DLL(s): {', '.join(bad)}")
    print(f"{path.name}: static CRT OK ({len(names)} imported DLL(s))")


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    check_pe(Path(sys.argv[1]))


if __name__ == "__main__":
    main()

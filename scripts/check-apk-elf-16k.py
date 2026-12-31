#!/usr/bin/env python3
"""Fail if a 64-bit shared library inside an APK is not 16 KB ELF-aligned.

usage: check-apk-elf-16k.py <apk>

Reads PT_LOAD p_align from every lib/arm64-v8a/*.so and lib/x86_64/*.so entry.
Pure Python 3 stdlib; no NDK or signing keys.
"""
from __future__ import annotations

from pathlib import Path
import struct
import sys
import zipfile

PAGE = 16384
CHECKED_ABIS = ("arm64-v8a", "x86_64")
PT_LOAD = 1
ELFCLASS64 = 2
ELFMAG = b"\x7fELF"


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def elf_load_alignments(data: bytes, label: str) -> list[int]:
    if len(data) < 64 or data[:4] != ELFMAG:
        fail(f"{label} is not an ELF file")
    ei_class = data[4]
    ei_data = data[5]
    if ei_class != ELFCLASS64:
        fail(f"{label} is not ELF64")
    endian = "<" if ei_data == 1 else ">" if ei_data == 2 else None
    if endian is None:
        fail(f"{label} has unknown ELF endianness {ei_data}")
    e_phoff = struct.unpack_from(endian + "Q", data, 32)[0]
    e_phentsize = struct.unpack_from(endian + "H", data, 54)[0]
    e_phnum = struct.unpack_from(endian + "H", data, 56)[0]
    if e_phentsize < 56 or e_phnum == 0:
        fail(f"{label} has no program headers")
    aligns = []
    for index in range(e_phnum):
        offset = e_phoff + index * e_phentsize
        if offset + 56 > len(data):
            fail(f"{label} program header {index} is truncated")
        p_type = struct.unpack_from(endian + "I", data, offset)[0]
        if p_type != PT_LOAD:
            continue
        p_align = struct.unpack_from(endian + "Q", data, offset + 48)[0]
        aligns.append(p_align)
    if not aligns:
        fail(f"{label} has no PT_LOAD segments")
    return aligns


def apk_native_libs(apk: Path) -> list[tuple[str, bytes]]:
    try:
        archive = zipfile.ZipFile(apk)
    except zipfile.BadZipFile:
        fail(f"{apk} is not a zip/APK")
    found = []
    with archive:
        for name in archive.namelist():
            parts = name.split("/")
            if len(parts) != 3 or parts[0] != "lib" or not parts[2].endswith(".so"):
                continue
            if parts[1] not in CHECKED_ABIS:
                continue
            found.append((name, archive.read(name)))
    return found


def check_apk(apk: Path) -> None:
    libs = apk_native_libs(apk)
    if not libs:
        fail(f"{apk.name} has no arm64-v8a or x86_64 shared libraries")
    failed = False
    for name, data in libs:
        aligns = elf_load_alignments(data, name)
        bad = [align for align in aligns if align < PAGE]
        if bad:
            failed = True
            print(
                f"FAIL: {name} PT_LOAD p_align {bad} is below 16 KB ({PAGE})",
                file=sys.stderr,
            )
        else:
            print(f"ok: {name} PT_LOAD p_align {aligns}")
    if failed:
        raise SystemExit(1)
    print(f"{apk.name}: {len(libs)} 64-bit libraries are 16 KB aligned")


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    check_apk(Path(sys.argv[1]))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Check that the app methods Rust calls by name are still in a release APK.

usage: check-android-r8-jni.py <apk> [lib.rs]

The expected classes, methods and signatures come from the JNI calls in lib.rs.
A call this script cannot read is a failure, so a new call shape cannot go unchecked.
Needs dexdump from the Android SDK build-tools; run it inside ./dev.sh.
"""
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

APP = 'jp.hatsuboshi.funkotplayer.'
FUNCTION = re.compile(r'^(?:pub(?:\([^)]*\))? )?fn (\w+)', re.M)
CLASS = re.compile(r'\bjni_str!\(\s*"(' + re.escape(APP) + r'\w+)"\s*\)')
CALL = re.compile(
    r'\bcall_static_method\(\s*&class,\s*JNIString::new\(\s*(?:"(\w+)"|(\w+))\s*\),'
    r'\s*(?:jni::)?jni_sig!\(\s*"([^"]+)"\s*\)')


def expected_methods(source):
    """Return {(class, method, signature)} for every app class lib.rs loads."""
    source = re.sub(r'^\s*//.*$', '', source, flags=re.M)
    starts = [m.start() for m in FUNCTION.finditer(source)] + [len(source)]
    expected = set()
    read = 0
    for start, end in zip(starts, starts[1:]):
        body = source[start:end]
        name = FUNCTION.match(body).group(1)
        classes = CLASS.findall(body)
        calls = CALL.findall(body)
        if not classes and not calls:
            continue
        if len(classes) != 1 or len(calls) != 1:
            raise ValueError(f'{name}: expected one app class and one readable static call, '
                             f'found {len(classes)} and {len(calls)}')
        read += 1
        literal, parameter, signature = calls[0]
        methods = [literal] if literal else passed_literals(source, name, parameter)
        expected.update((classes[0], method, signature) for method in methods)
    for what, total in (('load_class', len(re.findall(r'\bload_class\(', source))),
                        ('call_static_method', len(re.findall(r'\bcall_static_method\(', source)))):
        if total != read:
            raise ValueError(f'{total} {what} calls, but only {read} could be read')
    if not expected:
        raise ValueError('no app class is loaded over JNI')
    return expected


def passed_literals(source, function, parameter):
    """The method names given to a function that passes its parameter on to JNI."""
    methods = []
    for arguments in re.findall(r'(?<!fn )\b' + function + r'\((.*)', source):
        found = re.findall(r'"(\w+)"', arguments)
        if not found:
            raise ValueError(f'{function}({arguments}): the method name is not a literal')
        methods += found
    if not methods:
        raise ValueError(f'{function}: no caller gives a literal for `{parameter}`')
    return methods


def static_methods(dump):
    """Return (classes, {(class, method, signature)}) from `dexdump` output."""
    classes, methods = set(), set()
    owner = name = signature = None
    for line in dump.splitlines():
        if m := re.match(r"  Class descriptor  : 'L(.+);'$", line):
            owner = m.group(1).replace('/', '.')
            classes.add(owner)
        elif m := re.match(r"      name          : '(.+)'$", line):
            name = m.group(1)
        elif m := re.match(r"      type          : '(.+)'$", line):
            signature = m.group(1)
        elif m := re.match(r'      access        : 0x[0-9a-f]+ \((.*)\)$', line):
            if 'STATIC' in m.group(1).split() and signature.startswith('('):
                methods.add((owner, name, signature))
    return classes, methods


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    apk = Path(sys.argv[1])
    lib = Path(sys.argv[2]) if len(sys.argv) == 3 else \
        Path(__file__).resolve().parents[1] / 'src-tauri/src/lib.rs'
    try:
        expected = expected_methods(lib.read_text(encoding='utf-8'))
    except ValueError as error:
        sys.exit(f'FAIL: cannot read the JNI calls in {lib}: {error}')
    tools = sorted(Path(os.environ['ANDROID_HOME'], 'build-tools').glob('*/dexdump'))
    if not tools:
        sys.exit('FAIL: dexdump is not in the Android SDK build-tools')
    # Without this, a debug APK or one built with isMinifyEnabled off would pass and prove nothing.
    with zipfile.ZipFile(apk) as archive:
        dex = [archive.read(name) for name in archive.namelist()
               if re.fullmatch(r'classes\d*\.dex', name)]
    if not any(b'~~R8{' in data for data in dex):
        sys.exit(f'FAIL: {apk.name} has no DEX file written by R8')
    # dexdump reads every classes*.dex in an APK.
    dump = subprocess.run([tools[-1], apk], check=True, stdout=subprocess.PIPE,
                          encoding='utf-8', errors='replace').stdout
    classes, methods = static_methods(dump)

    failed = False
    for owner, method, signature in sorted(expected):
        if owner not in classes:
            problem = 'class is missing'
        elif (owner, method, signature) not in methods:
            problem = 'static method is missing'
        else:
            print(f'ok: {owner}.{method}{signature}')
            continue
        failed = True
        print(f'FAIL: {owner}.{method}{signature}: {problem}', file=sys.stderr)
    if failed:
        sys.exit(f'{lib.name} calls these by name; keep them in proguard-rules.pro.')
    print(f'{apk.name}: {len(expected)} JNI methods survive in {len(classes)} classes')


if __name__ == '__main__':
    main()

#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

LIB=src-tauri/src/lib.rs
PRO=src-tauri/gen/android/app/proguard-rules.pro
CONF=src-tauri/tauri.conf.json
BUILD_RS=src-tauri/build.rs
CARGO_TOML=src-tauri/Cargo.toml
MAIN_ACTIVITY=src-tauri/gen/android/app/src/main/java/jp/hatsuboshi/funkotplayer/MainActivity.kt

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

status=0

# Every app class Rust loads by name over JNI needs a `-keep ... { *; }` line.
#
# `load_class` and `call_static_method` take the class and the method as
# *strings*, so R8 sees no reference to either and is free to shrink or rename
# them. `{ *; }` is required rather than the class alone: keeping the class
# while its members are renamed fails in exactly the same way, so a bare
# `-keep class ...` line does not count and is reported as missing.
check_jni_keep_rules() {
    grep -o 'jni_str!("jp\.hatsuboshi\.funkotplayer\.[A-Za-z0-9_]*")' "$LIB" \
        | sed 's/^jni_str!("//; s/")$//' | sort -u > "$TMP/rust"
    grep -oE '^-keep class jp\.hatsuboshi\.funkotplayer\.[A-Za-z0-9_]+ *\{ *\*; *\}' "$PRO" \
        | sed -E 's/^-keep class //; s/ *\{ *\*; *\}$//' | sort -u > "$TMP/proguard"

    if diff "$TMP/rust" "$TMP/proguard"; then
        return 0
    fi
    echo "FAIL: JNI class names and R8 keep rules disagree." >&2
    echo "  '<' only in $LIB -- add '-keep class <name> { *; }' to $PRO" >&2
    echo "  '>' only in $PRO -- stale or misspelled keep rule; remove or fix it" >&2
    return 1
}

check_load_class_literals() {
    calls=$(grep -o 'load_class(' "$LIB" | wc -l | tr -d ' ')
    literals=$(grep -o 'jni_str!("jp\.hatsuboshi\.funkotplayer\.[A-Za-z0-9_]*")' "$LIB" \
        | wc -l | tr -d ' ')
    [ "$calls" = "$literals" ] && return 0
    echo "FAIL: $LIB has $calls load_class call(s) but $literals literal app-class name(s)." >&2
    echo "  A class name that is not a literal is invisible to the keep-rule check." >&2
    return 1
}

check_android_signed_release_build() {
    sh ./scripts/android-signed-release.test.sh && sh ./scripts/android-signed-release-build.test.sh
}

strip_slash_comments() {
    tr -d '\r' < "$1" | sed 's,//.*$,,'
}

check_android_min_sdk() {
    min_sdk=$(tr -d '\r' < "$CONF" | sed -n 's/^[[:space:]]*"minSdkVersion":[[:space:]]*\([0-9][0-9]*\)[[:space:]]*,\{0,1\}[[:space:]]*$/\1/p' | head -n 1)
    if [ -n "$min_sdk" ] && [ "$min_sdk" -ge 26 ]; then
        return 0
    fi
    echo "FAIL: $CONF minSdkVersion is '${min_sdk:-missing}'; must be >= 26 (libaaudio.so appears in NDK sysroot at API 26)." >&2
    return 1
}

check_android_16kb_alignment() {
    if strip_slash_comments "$BUILD_RS" | grep -Fq 'cargo:rustc-link-arg=-Wl,-z,max-page-size=16384'; then
        return 0
    fi
    echo "FAIL: $BUILD_RS must emit cargo:rustc-link-arg=-Wl,-z,max-page-size=16384 for Android 15+ 16 KB page alignment (additive link-arg, not CARGO_TARGET_*_RUSTFLAGS)." >&2
    return 1
}

# tao (0.38+) publishes the application Context to ndk-context in the Activity's
# onCreate, which cpal's AAudio host reads. ndk-context asserts that it is
# initialized only once, so a second initializer in the app aborts the process
# at launch, before tao forwards stderr to logcat (#202).
check_no_app_ndk_context_init() {
    if strip_slash_comments "$LIB" | grep -Eq 'initialize_android_context|JNI_OnLoad'; then
        echo "FAIL: $LIB must not initialize ndk-context or define JNI_OnLoad; tao's onCreate owns that initialization." >&2
        return 1
    fi
    return 0
}

check_no_app_class_find_class() {
    if hit=$(strip_slash_comments "$LIB" | awk '
        /find_class[[:space:]]*\(/ {
            in_call = 1
            buf = ""
            lines = 0
        }
        in_call {
            buf = buf " " $0
            lines++
            if (buf ~ /find_class[[:space:]]*\(.*jp[.\/]hatsuboshi[.\/]funkotplayer/) {
                print NR ":" buf
                exit 1
            }
            if ($0 ~ /;/ || lines >= 6) {
                in_call = 0
            }
        }
    '); then
        return 0
    fi
    echo "FAIL: $LIB calls find_class on an app class ($hit); use LoaderContext::Loader(&loader).load_class(...) instead." >&2
    return 1
}

check_android_dev_profile_opt_level() {
    dev_opt=$(tr -d '\r' < "$CARGO_TOML" | awk '
        { sub(/#.*$/, "") }
        /^\[profile\.dev\.package\."\*"\][[:space:]]*$/ { in_sec = 1; next }
        /^\[/ { in_sec = 0 }
        in_sec && /^[[:space:]]*opt-level[[:space:]]*=/ {
            sub(/^[^=]*=[[:space:]]*/, "")
            gsub(/[[:space:]"]+/, "")
            print
            exit
        }
    ')
    case "$dev_opt" in
        2|3|s|z) return 0 ;;
    esac
    echo "FAIL: $CARGO_TOML [profile.dev.package.\"*\"] opt-level is '${dev_opt:-missing}'; must be 2, 3, \"s\", or \"z\" so debug APKs do not run ~26x slower." >&2
    return 1
}

check_main_activity_import_guard() {
    if strip_slash_comments "$MAIN_ACTIVITY" | awk '
        /override[[:space:]]+fun[[:space:]]+onCreate[[:space:]]*\(/ {
            in_oncreate = 1
            text = ""
            depth = 0
        }
        in_oncreate {
            text = text " " $0
            opens = gsub(/\{/, "{", $0)
            closes = gsub(/\}/, "}", $0)
            depth += opens - closes
            if (depth <= 0 && text ~ /\{/) {
                in_oncreate = 0
            }
        }
        END {
            gsub(/[[:space:]]+/, " ", text)
            if (text ~ /if[[:space:]]*\([[:space:]]*savedInstanceState[[:space:]]*==[[:space:]]*null[[:space:]]*\)[[:space:]]*\{[[:space:]]*Import\.onIntent\([[:space:]]*this[[:space:]]*,[[:space:]]*intent[[:space:]]*\)/) {
                exit 0
            }
            exit 1
        }
    '; then
        return 0
    fi
    echo "FAIL: $MAIN_ACTIVITY onCreate must guard Import.onIntent(this, intent) with if (savedInstanceState == null) to prevent duplicate share-sheet imports." >&2
    return 1
}

check_import_has_in_flight_before_read_dir() {
    if strip_slash_comments "$LIB" | awk '
        /^fn[[:space:]]+take_pending_import[[:space:]]*\(/ {
            in_fn = 1
            depth = 0
            saw_open = 0
            in_flight_line = 0
            read_dir_line = 0
        }
        in_fn {
            if (in_flight_line == 0 && $0 ~ /android_import_has_in_flight[[:space:]]*\(/) {
                in_flight_line = NR
            }
            if (read_dir_line == 0 && $0 ~ /read_dir[[:space:]]*\([[:space:]]*&staging_dir[[:space:]]*\)/) {
                read_dir_line = NR
            }
            opens = gsub(/\{/, "{", $0)
            closes = gsub(/\}/, "}", $0)
            if (opens > 0) { saw_open = 1 }
            depth += opens - closes
            if (saw_open && depth <= 0) {
                in_fn = 0
            }
        }
        END {
            if (in_flight_line > 0 && read_dir_line > 0 && in_flight_line < read_dir_line) {
                exit 0
            }
            exit 1
        }
    '; then
        return 0
    fi
    echo "FAIL: $LIB take_pending_import must call android_import_has_in_flight() before read_dir(&staging_dir) so concurrent copies are not missed." >&2
    return 1
}

check_distribution_identity() {
    python3 scripts/check-distribution-identity.py
}

check_release_script_unit_tests() {
    PYTHONDONTWRITEBYTECODE=1 python3 -m unittest \
        scripts/test_check_apk_elf_16k.py \
        scripts/test_check_pe_static_crt.py
}

check_jni_keep_rules                 || status=1
check_load_class_literals            || status=1
check_android_signed_release_build   || status=1
check_android_min_sdk                || status=1
check_android_16kb_alignment         || status=1
check_no_app_ndk_context_init        || status=1
check_no_app_class_find_class        || status=1
check_android_dev_profile_opt_level  || status=1
check_main_activity_import_guard     || status=1
check_import_has_in_flight_before_read_dir || status=1
check_distribution_identity          || status=1
check_release_script_unit_tests      || status=1

if [ "$status" = 0 ]; then
    echo "release-only invariants: OK"
fi
exit "$status"

#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
script=$root/scripts/android-signed-release.sh
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp"; rm -rf "$tmp"' EXIT INT TERM

real_git=$(command -v git)
seed=$tmp/seed
engine_sha=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb

fail() {
    printf 'FAIL %s\n' "$1" >&2
    exit 1
}

must_have() {
    pattern=$1
    file=$2
    label=$3
    grep -q -- "$pattern" "$file" || {
        cat "$file" >&2
        fail "$label"
    }
}

must_not_have() {
    pattern=$1
    file=$2
    label=$3
    if grep -q -- "$pattern" "$file"; then
        cat "$file" >&2
        fail "$label"
    fi
}

mkdir -p "$tmp/bin" "$seed/src" "$seed/src-tauri" "$seed/scripts"
: > "$seed/src-tauri/Cargo.toml"
printf '{\n  "productName": "Fixture",\n  "version": "1.2.3",\n  "identifier": "app.fixture",\n}\n' > "$seed/src-tauri/tauri.conf.json"
printf 'fn main() {}\n' > "$seed/src/main.rs"
printf '%s\n' '/.secrets/' '/src-tauri/gen/android/' > "$seed/.gitignore"
cp "$script" "$seed/scripts/android-signed-release.sh"
cp "$root/scripts/install-apk.sh" "$seed/scripts/install-apk.sh"
cp "$root/scripts/check-android-r8-jni.py" "$seed/scripts/check-android-r8-jni.py"
cp "$root/scripts/check-apk-elf-16k.py" "$seed/scripts/check-apk-elf-16k.py"

cat > "$tmp/bin/id" << 'EOF'
#!/bin/sh
if [ "${1:-}" = "-un" ]; then
    printf '%s\n' owner
    exit 0
fi
exec /usr/bin/id "$@"
EOF
chmod +x "$tmp/bin/id"

cat > "$tmp/bin/git" << 'EOF'
#!/bin/sh
set -eu
repo=$PWD
if [ "${1:-}" = "-C" ]; then
    repo=$(CDPATH= cd -- "$2" && pwd)
    shift 2
fi
if [ "$repo" = "$FUNKOT_TEST_CORE" ]; then
    if [ "${1:-}" = rev-parse ]; then
        printf '%s\n' "$FUNKOT_TEST_ENGINE_SHA"
    fi
    exit 0
fi
printf '%s\n' "$*" >> "$FUNKOT_TEST_GIT_CALLS"
exec "$FUNKOT_TEST_REAL_GIT" -C "$repo" "$@"
EOF
chmod +x "$tmp/bin/git"

cat > "$tmp/bin/adb-device" << 'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$FUNKOT_TEST_ADB_DEVICE_CALLS"
[ "${FUNKOT_TEST_ROLE_REGISTERED:-1}" = 1 ] || exit 1
case "${1:-}" in
    --model)
        case "${2:-}" in
            release) printf '%s\n' Pixel_10_Pro ;;
            r4) printf '%s\n' R4 ;;
            *) exit 1 ;;
        esac
        ;;
    --serial)
        [ "${FUNKOT_TEST_EXPECTED_SERIAL_STATUS:-ok}" = ok ] || exit 1
        case "${2:-}" in
            release) printf '%s\n' "${FUNKOT_TEST_EXPECTED_SERIAL-release-serial}" ;;
            r4) printf '%s\n' r4-serial ;;
            *) exit 1 ;;
        esac
        ;;
    *)
        exit 1
        ;;
esac
EOF
chmod +x "$tmp/bin/adb-device"

cat > "$tmp/bin/adb" << 'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$FUNKOT_TEST_ADB_CALLS"
case "${1:-}" in
    connect)
        # The real adb exits 0 for all of these.
        case "${FUNKOT_TEST_CONNECT:-ok}" in
            ok) printf 'connected to %s\n' "$2" ;;
            unreachable) printf "failed to connect to '%s': Connection refused\n" "$2" ;;
            refused) printf 'failed to connect to %s\n' "$2" ;;
        esac
        exit 0
        ;;
esac
[ "${1:-}" = -s ] || exit 1
addr=$2
shift 2
case "$addr" in
    10.0.0.9:5555) device_serial=release-serial ;;
    *) device_serial=$addr ;;
esac
case "${1:-}" in
    get-state)
        printf '%s\n' "${FUNKOT_TEST_USB_STATE:-device}"
        ;;
    shell)
        case "${2:-}" in
            getprop)
                case "${3:-}" in
                    ro.serialno)
                        case "${FUNKOT_TEST_ACTUAL_SERIAL_STATUS:-ok}" in
                            fail)
                                exit 1
                                ;;
                            matching-output-fails)
                                printf '%s\n' "${FUNKOT_TEST_ACTUAL_SERIAL-$device_serial}"
                                exit 1
                                ;;
                        esac
                        printf '%s\n' "${FUNKOT_TEST_ACTUAL_SERIAL-$device_serial}"
                        ;;
                    ro.product.model)
                        printf '%s\n' Pixel_10_Pro
                        ;;
                esac
                ;;
        esac
        ;;
    install)
        if [ -n "${FUNKOT_TEST_INSTALL_MARKER:-}" ]; then
            : > "$FUNKOT_TEST_INSTALL_MARKER"
            printf '%s\n' "$addr" > "$FUNKOT_TEST_INSTALL_ADDR"
        fi
        ;;
esac
EOF
chmod +x "$tmp/bin/adb"

cat > "$seed/dev.sh" << 'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$FUNKOT_TEST_CALLS"
case "${1:-}" in
    npx)
        [ "${FUNKOT_TEST_BUILD:-ok}" = ok ] || exit 7
        mkdir -p src-tauri/gen/android/app/build/outputs/apk/universal/release
        python3 - "$PWD/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk" << 'PY'
import struct, sys, zipfile
apk = sys.argv[1]
ehsize, phentsize = 64, 56
data = bytearray(ehsize + phentsize)
data[0:4] = b"\x7fELF"
data[4] = 2
data[5] = 1
data[6] = 1
struct.pack_into("<H", data, 16, 3)
struct.pack_into("<H", data, 18, 183)
struct.pack_into("<I", data, 20, 1)
struct.pack_into("<Q", data, 32, ehsize)
struct.pack_into("<H", data, 52, ehsize)
struct.pack_into("<H", data, 54, phentsize)
struct.pack_into("<H", data, 56, 1)
struct.pack_into("<I", data, ehsize, 1)
struct.pack_into("<Q", data, ehsize + 48, 16384)
with zipfile.ZipFile(apk, "w") as archive:
    archive.writestr("lib/arm64-v8a/libfunkot_player.so", bytes(data))
PY
        ;;
    python3)
        printf '%s\n' "$*" >> "$FUNKOT_TEST_CALLS"
        ;;
    sh)
        case "${3:-}" in
            *apksigner*)
                if [ "${FUNKOT_TEST_CERT:-valid}" = invalid ]; then
                    printf '%s\n' 'SHA-256 digest: invalid'
                else
                    printf '%s\n' 'SHA-256 digest: b02a1ea592bb55da0502c37fa9d6d26870e05d2fd3b6ab79d8aad1c56a01a9e3'
                fi
                ;;
            *aapt*)
                printf "package: name='%s' versionCode='1002003' versionName='%s' platformBuildVersionName='16'\n" \
                    app.fixture "${FUNKOT_TEST_APK_VERSION:-1.2.3}"
                ;;
            *)
                shell=$3
                shift 4
                sh -c "$shell" -- "$@"
                ;;
        esac
        ;;
    adb)
        shift
        exec adb "$@"
        ;;
esac
EOF
chmod +x "$seed/dev.sh"

cat > "$seed/scripts/check-funkot-core-commit.sh" << 'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$seed/scripts/check-funkot-core-commit.sh"

cat > "$seed/scripts/check-release-invariants.sh" << 'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$seed/scripts/check-release-invariants.sh"

"$real_git" -c init.defaultBranch=fixture init -q "$seed"
"$real_git" -C "$seed" config user.name 'Signed release test'
"$real_git" -C "$seed" config user.email 'signed-release-test@example.invalid'
"$real_git" -C "$seed" config core.hooksPath .git/hooks
"$real_git" -C "$seed" add .gitignore src src-tauri/Cargo.toml src-tauri/tauri.conf.json dev.sh scripts
"$real_git" -C "$seed" -c commit.gpgsign=false commit -qm 'Fixture base'
base_sha=$("$real_git" -C "$seed" rev-parse HEAD)
printf 'requested revision\n' > "$seed/release.txt"
"$real_git" -C "$seed" add release.txt
"$real_git" -C "$seed" -c commit.gpgsign=false commit -qm 'Requested player revision'
player_sha=$("$real_git" -C "$seed" rev-parse HEAD)

new_fixture() {
    case_dir=$tmp/$1
    player=$case_dir/owner/funkot-player
    core=$case_dir/owner/funkot-autodj-for-ui
    handoff=$case_dir/handoff
    calls=$case_dir/calls
    git_calls=$case_dir/git-calls
    adb_calls=$case_dir/adb-calls
    adb_device_calls=$case_dir/adb-device-calls
    mkdir -p "$case_dir/owner" "$core/.git" "$handoff" "$case_dir/drop"
    "$real_git" clone -q --no-hardlinks "$seed" "$player"
    "$real_git" -C "$player" config core.hooksPath .git/hooks
    mkdir -p "$player/src-tauri/gen/android" "$player/.secrets"
    : > "$player/src-tauri/gen/android/keystore.properties"
    : > "$player/.secrets/upload-keystore.jks"
    : > "$calls"
    : > "$git_calls"
    : > "$adb_calls"
    : > "$adb_device_calls"
    printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$player_sha" "$engine_sha" > "$handoff/p.meta"
    "$real_git" -C "$seed" bundle create "$handoff/p.bundle" HEAD
}

run_release() {
    PATH="$tmp/bin:$PATH" \
        FUNKOT_TEST_CALLS="$calls" \
        FUNKOT_TEST_GIT_CALLS="$git_calls" \
        FUNKOT_TEST_REAL_GIT="$real_git" \
        FUNKOT_TEST_CORE="$core" \
        FUNKOT_TEST_ENGINE_SHA="$engine_sha" \
        FUNKOT_TEST_ADB_CALLS="$adb_calls" \
        FUNKOT_TEST_ADB_DEVICE_CALLS="$adb_device_calls" \
        FUNKOT_OWNER_PLAYER="${FUNKOT_TEST_OWNER_PLAYER-$player}" \
        XDG_CONFIG_HOME="$case_dir/config" \
        FUNKOT_HANDOFF_DIR="$handoff" \
        FUNKOT_APK_DROP="$case_dir/drop/app.apk" \
        FUNKOT_HOST_ADB="${FUNKOT_TEST_HOST_ADB:-$tmp/bin/adb}" \
        "$player/scripts/android-signed-release.sh" "$@"
}

snapshot_tree() (
    CDPATH= cd -- "$1"
    find . -type f -exec sha256sum {} \; | LC_ALL=C sort > "$2"
)

new_fixture clean
[ -z "$("$real_git" -C "$player" status --porcelain)" ] || fail 'clean fixture has nonignored changes'
run_release prepare
must_have "^PLAYER_SHA=$player_sha$" "$handoff/p.meta" 'prepare did not export the fixed player SHA'
"$real_git" -C "$player" bundle verify "$handoff/p.bundle" > /dev/null 2>&1

run_release build > "$case_dir/build.log"
must_have '^npx tauri android build --apk --target aarch64$' "$calls" 'build did not run the signed build command'
must_have 'check-android-r8-jni.py' "$calls" 'build did not check R8 JNI methods on the signed APK'
must_not_have '^adb ' "$calls" 'build probed or installed a connected device'
must_have "^PLAYER_SHA=$player_sha$" "$case_dir/drop/app.apk.identity" 'build did not preserve player identity'
must_have "^ENGINE_SHA=$engine_sha$" "$case_dir/drop/app.apk.identity" 'build did not preserve engine identity'

apk_sha=$(sha256sum "$case_dir/drop/app.apk" | cut -d' ' -f1)
last_block() { sed -n '/^== signed build result ==$/,$p' "$1"; }
last_block "$case_dir/build.log" > "$case_dir/build.result"
cmp "$case_dir/drop/app.apk.result" "$case_dir/build.result" ||
    fail 'the saved result differs from the last block of the build log'
for line in 'result:      ready' "player:      $player_sha (clean checkout)" \
    "core:        $engine_sha (matches the pin)" "apk:         built, SHA-256 $apk_sha" \
    'package:     app.fixture 1.2.3 (1002003)' 'certificate: verified, ' \
    "copied:      $case_dir/drop/app.apk (same SHA-256)" 'install:     not run'; do
    must_have "^$line" "$case_dir/build.result" "build result lacks: $line"
done

: > "$calls"
run_release install
must_have '^sh ' "$calls" 'install did not verify the APK certificate'
must_not_have '^adb ' "$calls" 'install bypassed the role-aware installer'
must_have '^--serial release$' "$adb_device_calls" 'install did not resolve the release role'
must_not_have '^release$' "$adb_device_calls" 'install searched for the device over wireless debugging'
must_not_have '^connect ' "$adb_calls" 'install connected over wireless debugging'
must_have '^-s release-serial install -r ' "$adb_calls" 'install did not use the release role serial over USB'

: > "$calls"
if FUNKOT_TEST_CERT=invalid run_release install >/dev/null 2>"$tmp/invalid-cert.err"; then
    fail 'install accepted an invalid certificate'
fi
must_have '^sh ' "$calls" 'invalid certificate was not checked'
must_not_have '^adb ' "$calls" 'invalid certificate reached adb'

echo 'PASS clean fixed-SHA prepare/build, build/install separation and invalid certificate'

new_fixture registered-owner
export FUNKOT_TEST_OWNER_PLAYER=
chmod 555 "$handoff"
snapshot_tree "$handoff" "$case_dir/handoff.before"
run_release owner-set "$player" > /dev/null
run_release plan > "$case_dir/plan"
must_have '^owner=set$' "$case_dir/plan" 'plan does not see the registration'
run_release build > "$case_dir/build.log" 2>&1 || {
    cat "$case_dir/build.log" >&2
    fail 'build failed with a registered owner and a read-only handoff'
}
must_have '^result:      ready$' "$case_dir/build.log" 'registered owner build is not ready'
run_release install > /dev/null
must_have '^-s release-serial install -r ' "$adb_calls" 'registered owner did not install'
# The adb stand-in records the pairing and then refuses it.
run_release pair 10.0.0.9 40000 123456 > /dev/null 2>&1 || true
must_have '^pair 10.0.0.9:40000 123456$' "$adb_calls" 'registered owner did not reach pairing'
snapshot_tree "$handoff" "$case_dir/handoff.after"
cmp "$case_dir/handoff.before" "$case_dir/handoff.after" || fail 'the owner wrote to the handoff directory'
unset FUNKOT_TEST_OWNER_PLAYER
echo 'PASS a registered owner plans, builds, installs and pairs with a read-only handoff'

# A failed build ends with the same block, keeps its exit status and leaves no ready APK.
refuse_build() {
    refused=$1
    want_status=$2
    want_stage=$3
    want_line=$4
    shift 4
    new_fixture "$refused"
    release_status=0
    (export "$@"; run_release build) > "$case_dir/build.log" 2>&1 || release_status=$?
    [ "$release_status" -eq "$want_status" ] || fail "$refused exited $release_status, expected $want_status"
    last_block "$case_dir/build.log" > "$case_dir/build.result"
    must_have "^result:      FAILED during: $want_stage (exit $want_status)$" "$case_dir/build.result" "$refused result"
    must_have "^$want_line$" "$case_dir/build.result" "$refused detail"
    must_have '^copied:      no$' "$case_dir/build.result" "$refused copy state"
    [ -z "$(ls "$case_dir/drop")" ] || fail "$refused published an APK"
    echo "PASS build reports $refused at the end"
}

refuse_build build-failure 7 'building the signed APK' 'apk:         not built' FUNKOT_TEST_BUILD=broken
refuse_build invalid-certificate 1 'verifying the certificate' 'certificate: FAILED' FUNKOT_TEST_CERT=invalid
refuse_build other-version 1 'verifying the package and version' 'package:     FAILED' FUNKOT_TEST_APK_VERSION=1.2.2

role_install_fixture() {
    new_fixture "$1"
    : > "$case_dir/drop/app.apk"
    : > "$case_dir/adb-calls"
    : > "$case_dir/adb-device-calls"
    install_marker=$case_dir/install-ran
    install_addr=$case_dir/install-addr
}

run_role_install() {
    PATH="$tmp/bin:$PATH" \
        FUNKOT_TEST_ADB_CALLS="$case_dir/adb-calls" \
        FUNKOT_TEST_ADB_DEVICE_CALLS="$case_dir/adb-device-calls" \
        FUNKOT_TEST_INSTALL_MARKER="$install_marker" \
        FUNKOT_TEST_INSTALL_ADDR="$install_addr" \
        "$@"
}

role_install_accepts_matching_serial() {
    role_install_fixture matching-role
    run_role_install run_release install > "$case_dir/release.log" 2>&1
    [ -f "$install_marker" ] || {
        cat "$case_dir/release.log" >&2
        fail 'matching release serial did not install'
    }
    [ "$(cat "$install_addr")" = release-serial ] ||
        fail "matching role installed on $(cat "$install_addr") instead of the release device"
    must_not_have '^connect ' "$case_dir/adb-calls" 'install used wireless debugging without an address'
    echo 'PASS install uses the release role serial over USB'
}

role_install_accepts_named_role() {
    role_install_fixture named-role
    run_role_install run_release install r4 > "$case_dir/release.log" 2>&1 || {
        cat "$case_dir/release.log" >&2
        fail 'install r4 failed'
    }
    [ "$(cat "$install_addr")" = r4-serial ] ||
        fail "install r4 installed on $(cat "$install_addr")"
    must_have '^--serial r4$' "$case_dir/adb-device-calls" 'install r4 did not resolve the r4 role'
    echo 'PASS install puts the release APK on another release-signed role'
}

role_install_accepts_explicit_address() {
    role_install_fixture explicit-address
    FUNKOT_ADB_ADDR=10.0.0.9:5555 run_role_install run_release install > "$case_dir/release.log" 2>&1 || {
        cat "$case_dir/release.log" >&2
        fail 'install with an explicit address failed'
    }
    [ "$(cat "$install_addr")" = 10.0.0.9:5555 ] ||
        fail "explicit address installed on $(cat "$install_addr")"
    must_have '^connect 10.0.0.9:5555$' "$case_dir/adb-calls" 'explicit address did not connect over wireless debugging'
    echo 'PASS install uses wireless debugging only for an explicit address'
}

role_install_rejects() {
    label=$1
    role_install_fixture "$label"
    if [ "$label" = host-adb-not-executable ]; then
        # Git Bash on Windows cannot clear the execute bit, so the case cannot
        # be built there; the Linux checks still run it.
        probe=$case_dir/execute-bit-probe
        cp "$tmp/bin/adb" "$probe"
        chmod a-x "$probe"
        if [ -x "$probe" ]; then
            echo "SKIP install refuses $label: this platform keeps the execute bit"
            return 0
        fi
    fi
    status=0
    (
        case "$label" in
            direct-address-mismatch)
                export FUNKOT_ADB_ADDR=10.0.0.2:5555
                export FUNKOT_TEST_ACTUAL_SERIAL=wrong-serial
                ;;
            address-unreachable)
                export FUNKOT_ADB_ADDR=10.0.0.9:5555
                export FUNKOT_TEST_CONNECT=unreachable
                ;;
            address-not-paired)
                export FUNKOT_ADB_ADDR=10.0.0.9:5555
                export FUNKOT_TEST_CONNECT=refused
                ;;
            unregistered-role)
                export FUNKOT_TEST_ROLE_REGISTERED=0
                ;;
            expected-serial-unavailable)
                export FUNKOT_TEST_EXPECTED_SERIAL_STATUS=fail
                ;;
            empty-expected-serial)
                export FUNKOT_TEST_EXPECTED_SERIAL=
                ;;
            actual-serial-unavailable)
                export FUNKOT_TEST_ACTUAL_SERIAL_STATUS=fail
                ;;
            matching-serial-command-fails)
                export FUNKOT_TEST_ACTUAL_SERIAL_STATUS=matching-output-fails
                ;;
            empty-actual-serial)
                export FUNKOT_TEST_ACTUAL_SERIAL=
                ;;
            usb-not-ready)
                export FUNKOT_TEST_USB_STATE=unauthorized
                ;;
            host-adb-not-executable)
                cp "$tmp/bin/adb" "$case_dir/adb-not-executable"
                chmod a-x "$case_dir/adb-not-executable"
                export FUNKOT_TEST_HOST_ADB="$case_dir/adb-not-executable"
                ;;
        esac
        run_role_install run_release install
    ) > "$case_dir/release.log" 2>&1 || status=$?
    [ "$status" -ne 0 ] || {
        cat "$case_dir/release.log" >&2
        if [ -e "$install_marker" ]; then
            fail "$label installed on $(cat "$install_addr")"
        fi
        fail "$label unexpectedly succeeded"
    }
    [ ! -e "$install_marker" ] || fail "$label reached adb install"
    # The owner's adb.exe was not executable for their user, and the hidden
    # error read as "not attached"; adb's own error must reach the log.
    if [ "$label" = host-adb-not-executable ]; then
        grep -q 'Permission denied' "$case_dir/release.log" || {
            cat "$case_dir/release.log" >&2
            fail "$label hid the adb error"
        }
    fi
    rejection=$label
    case "$rejection" in
        address-unreachable)
            must_have 'not a pairing problem' "$case_dir/release.log" "$rejection did not name the network"
            must_not_have 'adb pair' "$case_dir/release.log" "$rejection asked for pairing"
            ;;
        address-not-paired)
            must_have 'adb pair <pairing-ip:port>' "$case_dir/release.log" "$rejection did not show how to pair"
            ;;
    esac
    case "$rejection" in
        address-*)
            must_not_have ' shell ' "$case_dir/adb-calls" "$rejection went on after the failed connection"
            [ "$(grep -c '^connect ' "$case_dir/adb-calls")" = 1 ] || fail "$rejection connected more than once"
            ;;
    esac
    echo "PASS install refuses $rejection"
}

role_install_accepts_matching_serial
role_install_accepts_named_role
role_install_accepts_explicit_address
role_install_rejects direct-address-mismatch
role_install_rejects address-unreachable
role_install_rejects address-not-paired
role_install_rejects unregistered-role
role_install_rejects expected-serial-unavailable
role_install_rejects empty-expected-serial
role_install_rejects actual-serial-unavailable
role_install_rejects matching-serial-command-fails
role_install_rejects empty-actual-serial
role_install_rejects usb-not-ready
role_install_rejects host-adb-not-executable

refuse_changed_player() {
    mode=$1
    state=$2
    new_fixture "$mode-$state"
    case "$state" in
        unstaged)
            printf '// owner unstaged edit\n' >> "$player/src/main.rs"
            ;;
        staged)
            printf '// owner staged edit\n' >> "$player/src/main.rs"
            "$real_git" -C "$player" add src/main.rs
            ;;
        untracked)
            printf 'fn extra() {}\n' > "$player/src/extra.rs"
            ;;
        merge)
            printf '%s\n' "$base_sha" > "$player/.git/MERGE_HEAD"
            printf 'Unfinished owner merge\n' > "$player/.git/MERGE_MSG"
            [ -z "$("$real_git" -C "$player" status --porcelain)" ] || fail 'merge fixture must have clean files'
            ;;
        assume-unchanged)
            "$real_git" -C "$player" update-index --assume-unchanged src/main.rs
            printf '// owner edit hidden by index flags\n' >> "$player/src/main.rs"
            [ -z "$("$real_git" -C "$player" status --porcelain)" ] || fail 'assume-unchanged fixture must hide the source edit'
            ;;
    esac
    "$real_git" -C "$player" status --porcelain > /dev/null
    snapshot_tree "$player" "$case_dir/player.before"
    snapshot_tree "$handoff" "$case_dir/handoff.before"
    release_status=0
    run_release "$mode" > "$case_dir/release.log" 2>&1 || release_status=$?
    if [ "$release_status" -eq 0 ]; then
        cat "$case_dir/release.log" >&2
    fi
    must_not_have '^npx tauri android build ' "$calls" "$mode $state started signed build"
    [ "$release_status" -ne 0 ] || fail "$mode accepted $state player state"
    if [ "$mode" = build ]; then
        must_not_have '^fetch ' "$git_calls" "build $state fetched before refusal"
        must_not_have '^merge ' "$git_calls" "build $state merged before refusal"
    else
        must_not_have '^bundle create ' "$git_calls" "prepare $state exported a bundle before refusal"
    fi
    snapshot_tree "$player" "$case_dir/player.after"
    cmp "$case_dir/player.before" "$case_dir/player.after" || fail "$mode $state changed owner source, index or Git state"
    snapshot_tree "$handoff" "$case_dir/handoff.after"
    cmp "$case_dir/handoff.before" "$case_dir/handoff.after" || fail "$mode $state changed the handoff"
    [ ! -e "$case_dir/drop/app.apk" ] || fail "$mode $state published an APK"
    echo "PASS $mode refuses $state and preserves owner state and handoff"
}

refuse_post_sync_change() {
    new_fixture post-sync
    "$real_git" -C "$player" checkout -q --detach "$base_sha"
    mkdir -p "$case_dir/after-sync"
    cat > "$player/.git/hooks/post-merge" << 'EOF'
#!/bin/sh
set -eu
printf '// owner edit during sync\n' >> src/main.rs
find . -type f -exec sha256sum {} \; | LC_ALL=C sort > "$FUNKOT_TEST_AFTER_SYNC/state"
: > "$FUNKOT_TEST_AFTER_SYNC/ran"
EOF
    chmod +x "$player/.git/hooks/post-merge"
    release_status=0
    FUNKOT_TEST_AFTER_SYNC="$case_dir/after-sync" run_release build > "$case_dir/release.log" 2>&1 || release_status=$?
    [ -f "$case_dir/after-sync/ran" ] || {
        cat "$case_dir/release.log" >&2
        fail 'post-sync fixture did not run its real post-merge hook'
    }
    [ "$("$real_git" -C "$player" rev-parse HEAD)" = "$player_sha" ] || fail 'post-sync fixture did not reach the requested SHA'
    if [ "$release_status" -eq 0 ]; then
        cat "$case_dir/release.log" >&2
    fi
    must_not_have '^npx tauri android build ' "$calls" 'post-sync source edit reached signed build'
    [ "$release_status" -ne 0 ] || fail 'build accepted a post-sync source edit'
    snapshot_tree "$player" "$case_dir/player.after"
    cmp "$case_dir/after-sync/state" "$case_dir/player.after" || fail 'post-sync refusal changed owner source, index or Git state'
    [ ! -e "$case_dir/drop/app.apk" ] || fail 'post-sync refusal published an APK'
    echo 'PASS build rechecks source after real fast-forward sync'
}

failures=0
for mode in build prepare; do
    for state in unstaged staged untracked merge assume-unchanged; do
        (refuse_changed_player "$mode" "$state") || failures=$((failures + 1))
    done
done
(refuse_post_sync_change) || failures=$((failures + 1))
[ "$failures" -eq 0 ] || fail "$failures player source-state regressions"
echo 'android signed release build: OK'

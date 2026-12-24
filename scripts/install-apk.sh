#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

usage() {
    echo "usage: $0 <debug|release> [device-role]" >&2
    echo "  installs that APK on the device adb-device names for the role" >&2
    echo "  (default: the role named like the APK). The device is reached over" >&2
    echo "  USB with the host adb (adb.exe under WSL, else adb; \$FUNKOT_HOST_ADB" >&2
    echo "  overrides). \$FUNKOT_ADB_ADDR=<ip:port> uses wireless debugging instead." >&2
}

KIND=${1:-}
ROLE=${2:-$KIND}
ADDR=${FUNKOT_ADB_ADDR:-}

if [ -z "$KIND" ]; then
    usage
    exit 1
fi

case "$KIND" in
    debug)
        APK="src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
        BUILD_CMD="./dev.sh npx tauri android build --debug --target aarch64"
        ;;
    release)
        APK="src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk"
        BUILD_CMD="./dev.sh npx tauri android build --target aarch64"
        ;;
    *)
        echo "no APK in this project named '$KIND' (expected debug or release)" >&2
        exit 1
        ;;
esac

if ! command -v adb-device >/dev/null 2>&1; then
    echo "adb-device is not on PATH" >&2
    echo "it holds this machine's device table (which device fills which role)." >&2
    echo "Install it from the android-device skill." >&2
    exit 1
fi

MODEL=$(adb-device --model "$ROLE") || { usage; exit 1; }
SERIAL=$(adb-device --serial "$ROLE") || { usage; exit 1; }
[ -n "$SERIAL" ] || {
    echo "adb-device returned no serial for role '$ROLE'" >&2
    exit 1
}

if [ ! -f "$APK" ]; then
    echo "no $KIND APK at $APK" >&2
    echo "build it first: $BUILD_CMD" >&2
    exit 1
fi

# Reads the serial of the selected device and installs only when it is the
# role's serial. A device in the wrong role would refuse the APK (different
# signing key), and the only way past that is an uninstall that wipes its data.
# shellcheck disable=SC2016
CHECK_AND_INSTALL='
    set -eu
    adb="$1"
    sel="$2"
    role="$3"
    model="$4"
    expected_serial="$5"
    apk="$6"

    actual_serial=$("$adb" -s "$sel" shell getprop ro.serialno) || {
        echo "refusing to install: cannot read serial for $sel" >&2
        exit 1
    }
    actual_serial=$(printf "%s" "$actual_serial" | tr -d "\r")
    actual_model=$("$adb" -s "$sel" shell getprop ro.product.model | tr -d "\r")

    if [ "$actual_serial" != "$expected_serial" ]; then
        echo "refusing to install: $sel is not the $role device" >&2
        echo "  expected: $role = $model (serial $expected_serial)" >&2
        echo "  found:    $actual_model (serial $actual_serial)" >&2
        echo "an APK signed for another role would fail here or force an adb" >&2
        echo "uninstall, which wipes that device'\''s app data" >&2
        exit 1
    fi

    echo "confirmed $role device: $model ($expected_serial)"
    "$adb" -s "$sel" install -r "$apk"
'

# `adb connect` exits 0 when it fails, so its message decides. A network failure
# carries the reason after "'address': "; a phone that answers and refuses has none.
# shellcheck disable=SC2016
CONNECT='
    set -eu
    sel="$1"
    said=$(adb connect "$sel" 2>&1) || true
    printf "%s\n" "$said"
    case "$said" in
        *"already connected to "* | *"connected to $sel"*) exit 0 ;;
        *"failed to connect to "*": "*)
            echo "cannot reach $sel. This is not a pairing problem." >&2
            echo "On the phone, open Developer options > Wireless debugging and keep that" >&2
            echo "screen open. Use the \"IP address & Port\" it shows now: the port changes" >&2
            echo "each time wireless debugging is turned on. Both must be on one network." >&2
            ;;
        *)
            echo "$sel answered but did not accept this computer. Do not retry the same command." >&2
            echo "Either the address is the pairing port, or the phone is not paired." >&2
            echo "1. On the phone: Developer options > Wireless debugging > Pair device with" >&2
            echo "   pairing code. It shows a code and a pairing address." >&2
            echo "2. On this computer, in this directory, run this with the pairing address" >&2
            echo "   and type the code when asked:" >&2
            echo "     ADB=1 ./dev.sh adb pair <pairing-ip:port>" >&2
            echo "   It ends with \"Successfully paired\"." >&2
            echo "3. Install again with the \"IP address & Port\" of the Wireless debugging" >&2
            echo "   screen itself, not the pairing address." >&2
            ;;
    esac
    exit 1
'

if [ -n "$ADDR" ]; then
    # Wireless, only when an address is given: through the shared adb server container.
    # shellcheck disable=SC2016
    ADB=1 ./dev.sh sh -c 'connect=$1; check=$2; shift 2; sh -c "$connect" -- "$2" && sh -c "$check" -- "$@"' -- \
        "$CONNECT" "$CHECK_AND_INSTALL" adb "$ADDR" "$ROLE" "$MODEL" "$SERIAL" "$APK"
    exit
fi

HOST_ADB=${FUNKOT_HOST_ADB:-}
if [ -z "$HOST_ADB" ]; then
    HOST_ADB=$(command -v adb.exe || command -v adb) || {
        echo "no host adb for USB: install Android platform-tools where this shell" >&2
        echo "can run it (adb.exe on the Windows PATH under WSL), set FUNKOT_HOST_ADB," >&2
        echo "or set FUNKOT_ADB_ADDR=<ip:port> to use wireless debugging" >&2
        exit 1
    }
fi

# adb's own error stays visible: "not found" and an adb this user cannot run
# (Permission denied) need different fixes.
state=$("$HOST_ADB" -s "$SERIAL" get-state | tr -d '\r') || state=
[ "$state" = device ] || {
    echo "the $ROLE device ($MODEL) is not ready over USB (state: ${state:-not attached})" >&2
    echo "connect it with a cable, unlock it and allow USB debugging" >&2
    exit 1
}

apk_arg=$APK
case "$HOST_ADB" in
    *.exe) apk_arg=$(wslpath -w "$(pwd)/$APK") ;;
esac

sh -c "$CHECK_AND_INSTALL" -- "$HOST_ADB" "$SERIAL" "$ROLE" "$MODEL" "$SERIAL" "$apk_arg"

#!/bin/sh
# Host paths default to this machine and are overridable:
#   FUNKOT_HANDOFF_DIR  Windows-visible dir (bundle + apk.sh); the owner only reads it
#   FUNKOT_APK_DROP     signed APK destination
#   FUNKOT_OWNER_PLAYER owner funkot-player checkout, else the one owner-set saved in
#                       the owner's own config directory
#   FUNKOT_ADB_ADDR     wireless ip:port; install uses USB unless this is set
set -eu

EXPECTED_CERT_SHA256=b02a1ea592bb55da0502c37fa9d6d26870e05d2fd3b6ab79d8aad1c56a01a9e3
APK_REL=src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk

die() { echo "$*" >&2; exit 1; }

require_clean_player() (
    CDPATH= cd "$1" || die "cannot enter player checkout: $1"
    expected=${2:-}
    actual=$(git rev-parse 'HEAD^{commit}') || die "cannot resolve player HEAD"
    [ -z "$expected" ] || [ "$actual" = "$expected" ] ||
        die "player HEAD is $actual, expected $expected"

    for marker in MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD rebase-merge rebase-apply sequencer BISECT_START; do
        marker_path=$(git rev-parse --git-path "$marker") ||
            die "cannot resolve player Git operation state: $marker"
        [ ! -e "$marker_path" ] || die "player has an unfinished Git operation: $marker"
    done

    player_status=$(git --no-optional-locks status --porcelain=v1 --untracked-files=all) ||
        die "cannot inspect player checkout"
    [ -z "$player_status" ] || die "player checkout is dirty; signed builds require a clean commit"

    verify_dir=$(mktemp -d) || die "cannot create temporary player index directory"
    trap 'rm -f "$verify_dir/index" "$verify_dir/index.lock"; rmdir "$verify_dir"' EXIT
    GIT_INDEX_FILE=$verify_dir/index
    export GIT_INDEX_FILE
    git -c core.splitIndex=false -c core.fsmonitor=false -c core.ignoreStat=false \
        read-tree "$actual" || die "cannot read player commit"
    player_contents=$(git --no-optional-locks \
        -c core.splitIndex=false -c core.fsmonitor=false -c core.ignoreStat=false \
        status --porcelain=v1 --untracked-files=all) || die "cannot verify player checkout contents"
    [ -z "$player_contents" ] || die "player checkout contents differ from its commit"
)

require_official_core() {
    player=$1
    [ -z "${FUNKOT_CORE_CANDIDATE_SHA:-}" ] ||
        die "FUNKOT_CORE_CANDIDATE_SHA is candidate-only and cannot produce a signed APK"
    FUNKOT_CORE_CANDIDATE_SHA= "$player/scripts/check-funkot-core-commit.sh"
}

usage() {
    echo "usage: $0 prepare|build|install|pair|connect|status|plan|owner-set [args]" >&2
    echo "  build                               signed build and handoff only; no device access" >&2
    echo "  install [device-role]               verify certificate and install over USB (role default: release)" >&2
    echo "  pair <ip> <pair-port> <code> [connect-port]" >&2
    echo "  connect <ip:port>" >&2
    echo "  owner-set [path]" >&2
}

handoff_dir() {
    if [ -n "${FUNKOT_HANDOFF_DIR:-}" ]; then
        printf '%s\n' "$FUNKOT_HANDOFF_DIR"
        return
    fi
    if [ -d /mnt/c/Users/flame/work ]; then
        printf '%s\n' /mnt/c/Users/flame/work
        return
    fi
    die "set FUNKOT_HANDOFF_DIR to a directory both WSL users can read"
}

drop_apk() {
    if [ -n "${FUNKOT_APK_DROP:-}" ]; then
        printf '%s\n' "$FUNKOT_APK_DROP"
        return
    fi
    printf '%s\n' /srv/funkot-agent/incoming-apk/app-universal-release.apk
}

# The owner runs code from this checkout, so the agent, who can write the handoff
# directory, must not be able to choose it.
owner_path_file() {
    printf '%s\n' "${XDG_CONFIG_HOME:-$HOME/.config}/funkot-player/owner.path"
}

# For messages, which the owner may paste: no home directory in them.
OWNER_PATH_LABEL='${XDG_CONFIG_HOME:-~/.config}/funkot-player/owner.path'

player_checkout_ok() {
    [ -f "$1/dev.sh" ] && [ -f "$1/src-tauri/Cargo.toml" ]
}

owner_player() {
    if [ -n "${FUNKOT_OWNER_PLAYER:-}" ]; then
        printf '%s\n' "$FUNKOT_OWNER_PLAYER"
        return
    fi
    file=$(owner_path_file)
    if [ -f "$file" ]; then
        path=$(tr -d '\r\n' < "$file")
        if [ -n "$path" ] && [ -d "$path" ] && player_checkout_ok "$path"; then
            printf '%s\n' "$path"
            return
        fi
    fi
    die "no valid owner checkout in $OWNER_PATH_LABEL; as the owner, run: apk.sh owner-set <checkout>"
}

player_root() {
    d=$(CDPATH= cd "$(dirname "$0")" && pwd)
    if player_checkout_ok "$d/.."; then
        CDPATH= cd "$d/.." && pwd
        return
    fi
    if player_checkout_ok "$PWD"; then
        printf '%s\n' "$PWD"
        return
    fi
    die "run this from a funkot-player checkout (need ./dev.sh)"
}

require_owner_user() {
    [ "$(id -un)" != "funkot-agent" ] || die "run build/pair as the owner via apk.sh pair, not funkot-agent and not host adb"
}

load_meta() {
    meta=$(handoff_dir)/p.meta
    [ -f "$meta" ] || die "missing $meta — run prepare from the agent tree first"
    PLAYER_SHA=$(sed -n 's/^PLAYER_SHA=//p' "$meta")
    ENGINE_SHA=$(sed -n 's/^ENGINE_SHA=//p' "$meta")
    [ -n "$PLAYER_SHA" ] || die "PLAYER_SHA missing in $meta"
    [ -n "$ENGINE_SHA" ] || die "ENGINE_SHA missing in $meta"
}

adb_do() {
    player=$1
    shift
    (CDPATH= cd "$player" && ADB=1 ./dev.sh adb "$@")
}

verify_cert() {
    player=$1
    apk=$2
    [ -f "$player/$apk" ] || die "no APK at $player/$apk"
    cert=$(
        CDPATH= cd "$player" && ./dev.sh sh -c '
            set -eu
            apk="$1"
            signer=$(ls /opt/android-sdk/build-tools/*/apksigner | tail -1)
            "$signer" verify --print-certs "$apk"
        ' -- "$apk"
    )
    echo "$cert" | grep -q "SHA-256 digest: $EXPECTED_CERT_SHA256" || {
        echo "$cert" >&2
        die "APK certificate is not the 0.1.6 release key"
    }
    echo "cert ok ($EXPECTED_CERT_SHA256)"
}

config_value() {
    sed -n '1,10s/^  "'"$2"'": "\([^"]*\)",$/\1/p' "$1/src-tauri/tauri.conf.json"
}

# Prints "<package> <version> (<version code>)" when the APK is the requested app and version.
verify_identity() {
    want="$(config_value "$1" identifier) $(config_value "$1" version)"
    badging=$(
        CDPATH= cd "$1" && ./dev.sh sh -c '
            set -eu
            aapt=$(ls /opt/android-sdk/build-tools/*/aapt | tail -1)
            "$aapt" dump badging "$1"
        ' -- "$2"
    ) || die "cannot read the APK package and version"
    line=$(printf '%s\n' "$badging" | grep '^package: ' | tr -d '\r')
    got=$(printf '%s\n' "$line" | sed -n "s/^package: name='\([^']*\)'.* versionName='\([^']*\)'.*/\1 \2/p")
    code=$(printf '%s\n' "$line" | sed -n "s/.* versionCode='\([^']*\)'.*/\1/p")
    [ -n "$code" ] && [ "$got" = "$want" ] || die "APK is '$got' (code '$code'), expected '$want'"
    printf '%s (%s)\n' "$got" "$code"
}

# The last lines of a build. Each value is set only after that step was observed.
build_report() {
    status=$1
    set +e
    echo "== signed build result =="
    if [ "$status" -eq 0 ]; then
        echo "result:      ready"
    else
        echo "result:      FAILED during: $stage (exit $status)"
    fi
    echo "player:      ${r_player:-not checked}"
    echo "core:        ${r_core:-not checked}"
    echo "apk:         ${r_apk:-not built}"
    echo "package:     ${r_package:-not checked}"
    echo "certificate: ${r_cert:-not checked}"
    echo "copied:      ${r_copy:-no}"
    echo "install:     not run (build never touches a device)"
    echo "playback:    not checked"
    if [ "$status" -eq 0 ]; then
        echo "next:        from the agent tree: ./scripts/android-signed-release.sh install [role]"
    else
        echo "next:        return these lines; the error is above them"
    fi
}

install_apk() {
    player=$1
    apk=$2
    role=$3
    verify_cert "$player" "$apk"
    (CDPATH= cd "$player" && ./scripts/install-apk.sh release "$role")
}

cmd_prepare() {
    player=$(player_root)
    CDPATH= cd "$player"
    [ "$(id -un)" = "funkot-agent" ] || echo "warning: prepare is meant to run in the agent tree" >&2

    player_sha=$(git rev-parse 'HEAD^{commit}') || die "cannot resolve player HEAD"
    require_clean_player "$player" "$player_sha"

    core=$player/../funkot-autodj-for-ui
    [ -e "$core/.git" ] || die "missing sibling funkot-autodj-for-ui at $core"

    require_official_core "$player"

    handoff=$(handoff_dir)
    drop=$(drop_apk)
    mkdir -p "$handoff" "$(dirname "$drop")"
    chmod 2775 "$(dirname "$drop")" 2>/dev/null || true

    engine_sha=$(git -C "$core" rev-parse HEAD)
    git bundle create "$handoff/p.bundle" HEAD
    printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$player_sha" "$engine_sha" > "$handoff/p.meta"
    cp -f "$player/scripts/android-signed-release.sh" "$handoff/android-signed-release.sh"
    chmod 755 "$handoff/android-signed-release.sh"
    cat > "$handoff/apk.sh" << 'EOF'
#!/bin/sh
exec "$(dirname "$0")/android-signed-release.sh" "$@"
EOF
    chmod 755 "$handoff/apk.sh"

    echo "bundle $(git rev-parse --short "$player_sha") engine $(git -C "$core" rev-parse --short HEAD)"
    echo "owner (return the last block, == signed build result ==):"
    echo "  $handoff/apk.sh build"
}

cmd_build() {
    require_owner_user
    stage="reading the handoff"
    trap 'status=$?; echo; build_report "$status"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    load_meta
    player=$(owner_player)
    [ -d "$player" ] || die "missing $player"
    CDPATH= cd "$player"

    [ -f src-tauri/gen/android/keystore.properties ] \
        || die "missing keystore.properties in the owner checkout"
    [ -f .secrets/upload-keystore.jks ] \
        || die "missing .secrets/upload-keystore.jks in the owner checkout"

    handoff=$(handoff_dir)
    [ -f "$handoff/p.bundle" ] || die "missing $handoff/p.bundle — agent must run prepare"

    stage="syncing the player source"
    require_clean_player "$player"
    echo "sync player $(printf '%.12s' "$PLAYER_SHA")"
    git fetch "$handoff/p.bundle" HEAD
    git merge --ff-only FETCH_HEAD
    require_clean_player "$player" "$PLAYER_SHA"
    r_player="$PLAYER_SHA (clean checkout)"

    stage="syncing the core source"
    core=$player/../funkot-autodj-for-ui
    [ -e "$core/.git" ] || die "missing $core — clone funkot-autodj as funkot-autodj-for-ui"
    echo "sync engine $(printf '%.12s' "$ENGINE_SHA")"
    git -C "$core" fetch origin
    git -C "$core" checkout "$ENGINE_SHA"

    require_official_core "$player"
    r_core="$ENGINE_SHA (matches the pin)"

    stage="checking release invariants"
    ./scripts/check-release-invariants.sh
    stage="building the signed APK"
    # The fast-forward above can change package-lock.json; node_modules must follow it.
    ./dev.sh npm ci
    ./dev.sh npx tauri android build --apk --target aarch64
    [ -f "$APK_REL" ] || die "signed APK not produced (unsigned-only cannot be installed)"
    apk_sha=$(sha256sum "$APK_REL" | cut -d' ' -f1)
    r_apk="built, SHA-256 $apk_sha"

    stage="verifying the certificate"
    r_cert=FAILED
    verify_cert "$player" "$APK_REL"
    r_cert="verified, SHA-256 $EXPECTED_CERT_SHA256"
    stage="verifying the package and version"
    r_package=FAILED
    package=$(verify_identity "$player" "$APK_REL")
    r_package=$package

    stage="checking R8 JNI methods on the signed APK"
    ./dev.sh python3 scripts/check-android-r8-jni.py "$APK_REL"
    stage="checking ELF 16 KB alignment on the signed APK"
    python3 scripts/check-apk-elf-16k.py "$APK_REL"

    stage="copying the APK"
    drop=$(drop_apk)
    mkdir -p "$(dirname "$drop")"
    rm -f "$drop.identity" "$drop.result"
    cp -f "$APK_REL" "$drop"
    [ "$(sha256sum "$drop" | cut -d' ' -f1)" = "$apk_sha" ] || die "the copy at $drop differs from the built APK"
    chmod 644 "$drop"
    printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$PLAYER_SHA" "$ENGINE_SHA" > "$drop.identity"
    r_copy="$drop (same SHA-256)"
    # The agent tree reads this instead of asking the owner to paste a log. The
    # install runs there too: the owner's user may be unable to start Windows
    # programs from WSL.
    build_report 0 > "$drop.result"
    chmod 644 "$drop.result"
}

cmd_install() {
    [ "$#" -le 1 ] || die "usage: $0 install [device-role]"
    role=${1:-release}
    drop=$(drop_apk)
    if [ "$(id -un)" = "funkot-agent" ]; then
        player=$(player_root)
        apk=$drop
        [ -f "$apk" ] || die "missing $apk — owner must run build"
        dest=$player/$APK_REL
        mkdir -p "$(dirname "$dest")"
        cp -f "$apk" "$dest"
    else
        player=$(owner_player)
        if [ ! -f "$player/$APK_REL" ]; then
            [ -f "$drop" ] || die "missing signed APK (build first)"
            mkdir -p "$(dirname "$player/$APK_REL")"
            cp -f "$drop" "$player/$APK_REL"
        fi
    fi
    install_apk "$player" "$APK_REL" "$role"
    echo "installed on $role: SHA-256 $(sha256sum "$player/$APK_REL" | cut -d' ' -f1), certificate verified; playback not checked"
}

cmd_pair() {
    require_owner_user
    [ "$#" -ge 3 ] || die "usage: $0 pair <ip> <pair-port> <code> [connect-port]"
    ip=$1
    pair_port=$2
    code=$3
    connect_port=${4:-}
    player=$(owner_player)
    adb_do "$player" pair "$ip:$pair_port" "$code"
    if [ -n "$connect_port" ]; then
        adb_do "$player" connect "$ip:$connect_port"
    fi
    adb_do "$player" devices -l
}

cmd_connect() {
    [ "$#" -eq 1 ] || die "usage: $0 connect <ip:port>"
    if [ "$(id -un)" = "funkot-agent" ]; then
        player=$(player_root)
    else
        player=$(owner_player)
    fi
    adb_do "$player" connect "$1"
    adb_do "$player" devices -l
}

drop_matches_meta() {
    meta=$(handoff_dir)/p.meta
    drop=$(drop_apk)
    [ -f "$meta" ] && [ -f "$drop" ] && [ -f "$drop.identity" ] || return 1
    meta_player=$(sed -n 's/^PLAYER_SHA=//p' "$meta")
    meta_engine=$(sed -n 's/^ENGINE_SHA=//p' "$meta")
    id_player=$(sed -n 's/^PLAYER_SHA=//p' "$drop.identity")
    id_engine=$(sed -n 's/^ENGINE_SHA=//p' "$drop.identity")
    [ -n "$meta_player" ] && [ "$meta_player" = "$id_player" ] && [ "$meta_engine" = "$id_engine" ]
}

owner_configured() {
    if [ -n "${FUNKOT_OWNER_PLAYER:-}" ]; then
        return 0
    fi
    file=$(owner_path_file)
    [ -f "$file" ] || return 1
    [ -n "$(tr -d '\r\n' < "$file")" ]
}

cmd_plan() {
    if [ ! -f "$(handoff_dir)/p.meta" ]; then
        next=prepare
    elif drop_matches_meta; then
        next=reuse
    else
        next=build
    fi
    if [ "$next" = "prepare" ]; then
        owner=n/a
    elif owner_configured; then
        owner=set
    elif [ "$(id -un)" = "funkot-agent" ]; then
        owner=unknown
    else
        owner=missing
    fi
    printf 'next=%s\n' "$next"
    printf 'owner=%s\n' "$owner"
    printf 'pair=use-apk-sh\n'
    printf 'github_read=connector-or-approved-gh\n'
}

cmd_owner_set() {
    [ "$(id -un)" != "funkot-agent" ] ||
        die "run owner-set as the owner, not as funkot-agent"
    if [ "$#" -eq 0 ]; then
        player=$(player_root)
    elif [ "$#" -eq 1 ]; then
        [ -d "$1" ] || die "not a directory: $1"
        player=$(CDPATH= cd -- "$1" && pwd)
        player_checkout_ok "$player" ||
            die "not a funkot-player checkout (need ./dev.sh and src-tauri/Cargo.toml)"
    else
        die "usage: $0 owner-set [path]"
    fi
    [ -f "$player/src-tauri/gen/android/keystore.properties" ] ||
        die "missing keystore.properties in the checkout"
    [ -f "$player/.secrets/upload-keystore.jks" ] ||
        die "missing .secrets/upload-keystore.jks in the checkout"

    file=$(owner_path_file)
    umask 077
    mkdir -p "$(dirname "$file")" || die "cannot create the directory of $OWNER_PATH_LABEL"
    tmp=$file.tmp.$$
    printf '%s\n' "$player" > "$tmp" || {
        rm -f "$tmp"
        die "cannot write $OWNER_PATH_LABEL"
    }
    mv "$tmp" "$file"
    printf '%s\n' "$player"
}

cmd_status() {
    handoff=$(handoff_dir)
    drop=$(drop_apk)
    echo "handoff $handoff"
    if [ -f "$handoff/p.meta" ]; then
        cat "$handoff/p.meta"
    else
        echo "p.meta: absent"
    fi
    if [ -f "$drop" ]; then
        ls -l "$drop"
    else
        echo "apk: absent"
    fi
    if [ "$(id -un)" = "funkot-agent" ] && player=$(player_root 2>/dev/null); then
        adb_do "$player" devices -l || true
    elif player=$(owner_player 2>/dev/null); then
        adb_do "$player" devices -l || true
    fi
}

cmd=${1:-}
[ -n "$cmd" ] || { usage; exit 1; }
shift
case "$cmd" in
    prepare) cmd_prepare "$@" ;;
    build) cmd_build "$@" ;;
    install) cmd_install "$@" ;;
    pair) cmd_pair "$@" ;;
    connect) cmd_connect "$@" ;;
    status) cmd_status "$@" ;;
    plan) cmd_plan "$@" ;;
    owner-set) cmd_owner_set "$@" ;;
    *) usage; exit 1 ;;
esac

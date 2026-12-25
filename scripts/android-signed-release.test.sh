#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
script=$root/scripts/android-signed-release.sh
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp"; rm -rf "$tmp"' EXIT INT TERM

sha_a=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
sha_b=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
handoff=$tmp/handoff
config=$tmp/home/.config/funkot-player/owner.path

mkdir -p "$tmp/bin"
cat > "$tmp/bin/id" << 'EOS'
#!/bin/sh
if [ "${1:-}" = "-un" ]; then
    printf '%s\n' "$FUNKOT_TEST_USER"
    exit 0
fi
exec /usr/bin/id "$@"
EOS
chmod +x "$tmp/bin/id"

fail() {
    printf 'FAIL %s\n' "$1" >&2
    [ -z "${2:-}" ] || cat "$2" >&2
    exit 1
}

# run_as <user> <command> [args]; test_owner, test_xdg and test_handoff override the environment.
run_as() {
    user=$1
    shift
    PATH="$tmp/bin:$PATH" \
        FUNKOT_TEST_USER="$user" \
        FUNKOT_OWNER_PLAYER="${test_owner:-}" \
        FUNKOT_HANDOFF_DIR="${test_handoff:-$handoff}" \
        FUNKOT_APK_DROP="$tmp/drop/app.apk" \
        XDG_CONFIG_HOME="${test_xdg:-}" \
        HOME="$tmp/home" \
        "$script" "$@"
}

must_eq() {
    got=$1
    want=$2
    label=$3
    if [ "$got" != "$want" ]; then
        printf 'FAIL %s\n got:\n%s\n want:\n%s\n' "$label" "$got" "$want" >&2
        exit 1
    fi
}

must_plan() {
    must_eq "$(run_as "$1" plan)" "$(printf '%s\n' \
        "next=$2" \
        "owner=$3" \
        'pair=use-apk-sh' \
        'github_read=connector-or-approved-gh')" \
        "$4"
}

must_refuse() {
    label=$1
    user=$2
    shift 2
    if run_as "$user" "$@" >/dev/null 2>"$tmp/refused.err"; then
        fail "$label was accepted"
    fi
}

must_say() {
    grep -qF -- "$1" "$tmp/refused.err" || fail "$2" "$tmp/refused.err"
}

must_not_say() {
    if grep -qF -- "$1" "$tmp/refused.err"; then
        fail "$2" "$tmp/refused.err"
    fi
}

snapshot() {
    (CDPATH= cd -- "$1" && find . -type f -exec sha256sum {} \; | LC_ALL=C sort)
}

mkdir -p "$handoff" "$tmp/drop" "$tmp/home/Projects/funkot-player"
: > "$tmp/drop/app.apk"

must_plan owner prepare n/a 'missing meta prepares'

printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$sha_a" "$sha_b" > "$handoff/p.meta"
must_plan owner build missing 'stale Projects default is not an owner'
must_plan funkot-agent build unknown 'the agent does not call the registration missing'

mkdir -p "$(dirname "$config")"
printf '%s\n' "$tmp/home/not-a-checkout" > "$config"
must_plan owner build set 'owner.path counts without statting it'

printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$sha_a" "$sha_b" > "$tmp/drop/app.apk.identity"
must_plan owner reuse set 'matching drop is reused'

printf 'PLAYER_SHA=%s\nENGINE_SHA=%s\n' "$sha_b" "$sha_a" > "$tmp/drop/app.apk.identity"
must_plan owner build set 'different drop identity builds'

out=$(run_as owner plan)
if printf '%s\n' "$out" | grep -q 'adb pair'; then
    fail 'plan suggested host adb pair'
fi
if printf '%s\n' "$out" | grep -q 'gh '; then
    fail 'plan suggested sandbox gh'
fi

must_refuse 'pair as funkot-agent' funkot-agent pair
must_say 'apk.sh pair' 'pair error does not name apk.sh pair'
must_not_say 'adb pair' 'pair error suggested adb pair'

before=$(cat "$config")
must_refuse 'owner-set as funkot-agent' funkot-agent owner-set "$tmp/home"
must_say 'funkot-agent' 'owner-set does not say why the agent is refused'
must_not_say 'adb' 'owner-set agent error suggested adb'
must_eq "$(cat "$config")" "$before" 'owner-set as funkot-agent left owner.path unchanged'

must_refuse 'owner-set on a non-checkout' owner owner-set "$tmp/home/not-a-checkout"
must_eq "$(cat "$config")" "$before" 'failed owner-set left owner.path unchanged'

mkdir -p "$tmp/fake-player/src-tauri/gen/android" "$tmp/fake-player/.secrets"
fake=$(CDPATH= cd -- "$tmp/fake-player" && pwd)
: > "$fake/dev.sh"
: > "$fake/src-tauri/Cargo.toml"
: > "$fake/src-tauri/gen/android/keystore.properties"
: > "$fake/.secrets/upload-keystore.jks"

# A checkout named in the handoff directory, which the agent can write, is not the owner's choice.
rm "$config"
printf '%s\n' "$fake" > "$handoff/owner.path"
must_plan owner build missing 'owner.path in the handoff directory is not read'
must_refuse 'build with no registration' owner build
must_say 'apk.sh owner-set <checkout>' 'missing registration does not name the command'
must_say 'funkot-player/owner.path' 'missing registration does not name the file'
must_not_say "$tmp/home" 'missing registration printed the home directory'
rm "$handoff/owner.path"

# Registration needs no write access to the handoff directory. Root and Git Bash ignore the
# mode, so the same case also runs with a handoff path that nobody can create.
chmod 555 "$handoff"
handoff_before=$(snapshot "$handoff")
must_eq "$(run_as owner owner-set "$fake")" "$fake" 'owner-set prints checkout path'
must_eq "$(cat "$config")" "$fake" 'owner.path stores absolute checkout'
must_plan owner build set 'plan sees registered owner'
must_eq "$(snapshot "$handoff")" "$handoff_before" 'owner-set left the handoff directory unchanged'
chmod 755 "$handoff"

rm "$config"
: > "$tmp/not-a-directory"
test_handoff=$tmp/not-a-directory/handoff
must_eq "$(run_as owner owner-set "$fake")" "$fake" 'owner-set works without a handoff directory'
test_handoff=
must_eq "$(cat "$config")" "$fake" 'owner.path is saved without a handoff directory'

if [ "$(uname -s)" = Linux ]; then
    rm -r "$tmp/home/.config"
    (umask 022 && run_as owner owner-set "$fake" >/dev/null)
    must_eq "$(stat -c %a "$config" "$(dirname "$config")")" "$(printf '600\n700')" \
        'only the owner can read or replace the registration'
fi

test_xdg=$tmp/xdg
must_plan owner build missing 'XDG_CONFIG_HOME replaces ~/.config'
run_as owner owner-set "$fake" >/dev/null
must_eq "$(cat "$tmp/xdg/funkot-player/owner.path")" "$fake" 'owner-set follows XDG_CONFIG_HOME'
test_xdg=$tmp/not-a-directory
must_refuse 'owner-set with an unusable config directory' owner owner-set "$fake"
must_say 'cannot create the directory of' 'unusable config directory is not reported'
test_xdg=

printf '%s\n' "$tmp/stale-not-a-dir" > "$config"
must_refuse 'build with a stale owner.path' owner build
must_say 'owner-set' 'stale owner.path build missing owner-set message'

test_owner=$fake
must_refuse 'build without a bundle' owner build
must_not_say 'owner-set' 'FUNKOT_OWNER_PLAYER lost to a stale owner.path'
rm "$config"
must_plan owner build set 'FUNKOT_OWNER_PLAYER sets plan owner without owner.path'

echo "android signed release plan: OK"

#!/bin/sh
# Run the pinned AEL CLI on this repository's .ael/ spec, for example:
#   ./scripts/ael.sh check --strict
# The first run downloads the release and verifies its checksum.
set -eu

VERSION=0.3.0

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)
        asset=ael-x86_64-unknown-linux-gnu.tar.gz
        sha=77fb50379f891f3ae3923cd16dbd9d64b5da8dfcbc3b19fc58583ac9240c4b4c
        exe=ael
        tar=tar ;;
    MINGW*-x86_64|MSYS*-x86_64)
        asset=ael-x86_64-pc-windows-msvc.zip
        sha=0d3d608628754e8bd9ba0c7a80f57a0bd5e9fac2576b74dce46bbf38f860ff89
        exe=ael.exe
        # Git Bash's own tar cannot read a zip.
        tar=$(cygpath -u "$SYSTEMROOT")/System32/tar.exe ;;
    *)
        echo "ael.sh: no pinned AEL build for $(uname -s) $(uname -m)" >&2
        exit 1 ;;
esac

cd "$(dirname "$0")/.."
cache=${XDG_CACHE_HOME:-$HOME/.cache}/funkot-verification/ael-$VERSION
if [ ! -x "$cache/$exe" ]; then
    mkdir -p "$cache"
    tmp=$(mktemp -d "$cache/download.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT INT TERM
    curl -fsSL --retry 3 -o "$tmp/$asset" "https://github.com/0xff-ai/ael/releases/download/v$VERSION/$asset"
    echo "$sha  $tmp/$asset" | sha256sum -c - >&2
    (cd "$tmp" && "$tar" -xf "$asset")
    mv "$(find "$tmp" -type f -name "$exe")" "$cache/$exe"
    rm -rf "$tmp"
    trap - EXIT INT TERM
fi

# No background process: a daemon would keep the worktree in use.
AEL_NO_DAEMON=1 exec "$cache/$exe" "$@"

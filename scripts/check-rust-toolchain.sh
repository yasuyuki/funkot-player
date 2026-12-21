#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

toolchain_ver=$(tr -d '\r' < rust-toolchain.toml | sed -n 's/^channel = "\([^"]*\)"$/\1/p' | head -n 1)
if ! printf '%s' "$toolchain_ver" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
    echo "FAIL: rust-toolchain.toml must pin an exact X.Y.Z channel, got '${toolchain_ver:-missing}'" >&2
    exit 1
fi

versions_ver=$(tr -d '\r' < toolchain.versions | sed -n 's/^rust=\([^[:space:]]*\)$/\1/p' | head -n 1)
if [ "$versions_ver" != "$toolchain_ver" ]; then
    echo "FAIL: toolchain.versions rust='$versions_ver' != rust-toolchain.toml '$toolchain_ver'" >&2
    exit 1
fi

for dockerfile in Dockerfile verification/Dockerfile; do
    docker_ver=$(tr -d '\r' < "$dockerfile" | sed -n 's/^FROM rust:\([0-9.]*\)-.*$/\1/p' | head -n 1)
    if [ "$docker_ver" != "$toolchain_ver" ]; then
        echo "FAIL: $dockerfile rust='$docker_ver' != rust-toolchain.toml '$toolchain_ver'" >&2
        exit 1
    fi
done

echo "rust-toolchain pins: OK ($toolchain_ver)"

#!/bin/sh
set -eu

export ORG_GRADLE_PROJECT_funkotUsbDev=true
tauri android build --debug --apk --target aarch64 --config src-tauri/tauri.usb.conf.json

out=src-tauri/gen/android/app/build/outputs/apk/universal/debug
apk="$out/app-universal-debug.apk"
set -- "${ANDROID_HOME:?}"/build-tools/*/aapt
id=$("$1" dump badging "$apk" | sed -n "s/^package: name='\([^']*\)'.*/\1/p")
if [ "$id" != jp.hatsuboshi.funkotplayer.dev ]; then
    echo "Unexpected APK application ID '$id'. Do not install." >&2
    exit 1
fi
mv "$apk" "$out/Funkot-Dev.apk"
echo "$out/Funkot-Dev.apk ($id)"

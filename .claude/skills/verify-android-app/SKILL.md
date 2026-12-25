---
name: verify-android-app
description: >-
  Drive the real Funkot Player APK on a disposable Android emulator as a
  listener would and record what it does. Covers phone calls interrupting
  playback. Use after changing PlaybackService.kt or the pause path behind it,
  or to reproduce an Android playback report without a phone.
---
# Verify the Android app

Status: verified on Android 14 (API 34, x86_64). `app-play-then-pause` and
`shade-play-then-pause` fail on the code before
[#271](https://github.com/yasuyuki/funkot-player/issues/271) and pass after it;
`app-play-pause-play`, `app-paused-before-play` and `shade-play-pause-play` do so
for [#273](https://github.com/yasuyuki/funkot-player/issues/273).
The #273 scenarios and `no-press` also pass on Android 16 (API 36, `google_apis`),
the version the app targets.

Pick a feature from [features/README.md](features/README.md); its page states the
expected behavior, which is fixed before the run. Run from the player root.

A phone is out of bounds: it carries the owner's signed app, library and real
calls. The script accepts only an `emulator-*` serial.

## Launch

You need Python 3.12+, `adb`, and an Android SDK with `emulator`, `cmdline-tools`
and `system-images;android-34;default;x86_64`. If one is missing, the run is
blocked: say which.

Build the APK in CI from a pushed branch, then download it. It takes several
minutes, so start it before the rest.

```sh
gh workflow run android-dependencies.yml --ref BRANCH -f target=x86_64
gh run list --workflow android-dependencies.yml --branch BRANCH --event workflow_dispatch
gh run download RUN_ID --name android-x86_64-debug --dir WORK/apk
```

`WORK` is a new folder outside the checkout. Create an emulator that only this
run uses, with its files in `WORK`, and pick an even port that `adb devices` does
not list. The emulator keeps running, so start it in the background.

```sh
export ANDROID_AVD_HOME=WORK/avd    # create this folder first
echo no | "$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd -n funkot-verify \
  -k 'system-images;android-34;default;x86_64'
"$ANDROID_HOME/emulator/emulator" -avd funkot-verify -port 5580 \
  -no-window -no-audio -no-snapshot -prop qemu.hw.mainkeys=1
```

`mainkeys` makes a device without a navigation bar. This image's old WebView
reports no bottom inset, so the bar would cover the app's play button.

On Windows the first tool is `avdmanager.bat`, and both variables need Windows
paths. Ready when `adb -s emulator-5580 shell getprop sys.boot_completed` prints
`1`, about half a minute later.

## Doctor

- `gh run view RUN_ID --json headSha` is the commit you mean to check. Pass it as
  `--revision`.
- `adb -s emulator-5580 emu avd name` prints `funkot-verify`.

The script checks the rest before it installs anything: boot, no navigation bar,
locale, and that the app is not there yet. It also turns off heads-up
notifications on the emulator, because the call's would take the first tap.

## Drive

```sh
python3 scripts/android-interruption.py \
  --serial emulator-5580 --revision HEAD_SHA \
  --apk WORK/apk/universal/debug/app-universal-debug.apk --output WORK/evidence
```

`--only SCENARIO` runs one, and can be repeated. All eight take about three minutes
on one emulator; to go faster, share them out over several, each with its own AVD,
port and `--output`. The script's docstring gives the exit statuses.

## Evidence

`result.json` holds the revision, the APK's hash, the emulator image, and one
status per scenario: `pass`, `fail` (the app did something else), `blocked` (the
script could not reach the behavior) or `not-run`. Only `pass` counts. Next to it
are `adb.log`, `logcat.txt`, and per scenario the media session, the audio focus
stack during each call, and screenshots if it did not pass.

A `fail` on the app is a product finding. Report the scenario and leave its
expectation as it is. A `blocked` tap usually means a renamed control: compare
`during-call.png` or `during-next-call.png` with `src/lib/locales/en.ts`.

## Cleanup

The script uninstalls the app and records `cleanup`; anything but `pass` there
means the proof is incomplete. Then stop your emulator with
`adb -s emulator-5580 emu kill`, confirm that `adb devices` no longer lists it, move
the evidence to where the task keeps it, and delete `WORK`. Leave the adb server
and every other device alone: they are shared.

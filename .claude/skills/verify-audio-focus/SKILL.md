---
name: verify-audio-focus
description: >-
  Model-check how a phone call pauses Funkot Player on Android and how the
  music comes back, with TLC. Use after any change to pausedForTransientFocus,
  audioFocusListener, publishState, abandonAudioFocus, listenerPressedFrom,
  setPausedFromSession, onStartCommand or onDestroy in PlaybackService.kt, to
  toggle_pause, flip_paused, set_paused or onNativeControl in lib.rs, or to
  verification/audio_focus.
---
# Verify the audio focus

A call takes the audio focus from `PlaybackService.kt`. The service pauses the
music and sets `pausedForTransientFocus`; when the call ends, the focus comes
back and that flag resumes the music. `CONTEXT.md` names the two kinds of pause:
本人の一時停止 and 割り込みによる一時停止.

## Rules

- `YourPauseStays`: after you press pause, nothing but you starts the music
  again. Harm when broken: music you stopped during a call starts by itself
  when the call ends.
- `CallGivesMusicBack`: music that a call interrupted plays again once the call
  is over. Harm when broken: silence until you press play.

`YourPauseStays` holds. `CallGivesMusicBack` is a known finding on
[#271](https://github.com/yasuyuki/funkot-player/issues/271): in a call longer
than about a minute Android destroys the service, and the flag goes with it.
Whether to resume after such a call is the owner's open decision.

The listener can press in the app, on the lock screen or headset
(`setPausedFromSession`), and on the notification (`onStartCommand`). Each must
clear the flag. The runner turns each clear off in turn (`AppCancels`,
`SessionCancels`, `NotificationCancels`) and requires `YourPauseStays` to break.

## When to use

Run when a diff touches a name in the description. Sync commit:
`77e474fb893b14bd71991af787cbccf6a64eb4b2`. To see what changed since:

```sh
git diff 77e474fb893b14bd71991af787cbccf6a64eb4b2 -- src-tauri/src/lib.rs src-tauri/gen/android/app/src/main/java/jp/hatsuboshi/funkotplayer/PlaybackService.kt
```

Read every hunk in those functions. Move the sync commit forward only after you
confirm that each action in `verification/audio_focus/AudioFocus.tla`, with its
`\* FILE:FUNCTION | FRAGMENT` comment, describes the code at the new commit.

## Run

From the player root on Linux, with Python 3.12+ and Java 25, on a clean
committed checkout (the runner archives `HEAD`):

```sh
python3 -B -m unittest discover -s verification -p 'test_audio_focus.py'
python3 -B verification/check_source_switch.py --setup
python3 -B verification/check_audio_focus.py --output "$(mktemp -d)/audio-focus-proof"
```

`--setup` downloads the pinned TLC 1.7.4 jar. The run takes about five seconds.
Without a Linux host, push the topic: CI runs it in the `Playback models` job and
uploads `audio-focus-proof`.

Read `summary.json`:

- `KNOWN_FINDINGS`: each rule in `FINDINGS` still breaks, every other rule holds
  over the whole graph, and every variant breaks. This is the expected result.
- `PASS`: the same with `FINDINGS` empty.
- `FAIL` with `error`: read the message. Never report it as a pass.

## Read a failure

Read the TLC logs with the `/statechart` skill and
`verification/audio_focus/view.mjs`. It tells each violation as its shortest path
in plain words.

- `expects X to contain ...` or `no longer defines`: the cited code changed. Read
  the function. The same behavior in new words needs only the fragment updated.
  Changed behavior needs the action updated first; then the rules tell you
  whether the change is a bug.
- `writers changed` or `callers changed`: the flag or the pause is written
  somewhere new. If a listener's press reaches it, it must clear the flag. Model
  it, then update the expected counts. Do not edit the count alone.
- `missing the required checked counterexample`: a variant or a finding no longer
  breaks. If you fixed #271's long call, remove `CallGivesMusicBack` from
  `FINDINGS`. Otherwise find what weakened the model before trusting the result.
- `TLC did not finish the complete safety check`: `YourPauseStays` broke. Replay
  the path on the app with the `verify-android-app` skill. If the app follows it,
  report a product bug with the path. If it cannot, fix the action that differs.
  Keep the rule as it is.

## Update for an intended change

Change the code, the matching action, its source comment, and the counts in
`verification/check_audio_focus.py` in one commit. One action is one run of a
main-thread handler. Rerun, then redraw `verification/audio_focus/chart.mmd` with
`/statechart` from `AudioFocus.cfg` and the view, and move the sync commit.

## Scope

Bounds: at most three presses and two calls, in every order, with the service
stopping and the state being re-read at any point.

The app's button runs off the main thread. The model takes its flip and its clear
as one step, and the re-read as a later one. A call that arrives in the
microseconds between the flip and the clear is not covered.

No rule covers this known gap, though the chart shows it as a call that arrives
while the music keeps playing: if you press play during a call after the focus
was given back, Android refuses the focus, and nothing asks again until the
track changes. Until then the next call does not pause the music.

Left out: another app taking the focus for good and unplugged headphones (both
clear the flag and pause), auditions (pause is refused; see `verify-audition`),
Next, ducking, and whether Android delivers the focus change. The model is
written by hand: the source checks catch moved code and new writers, not a
changed meaning inside a cited function.

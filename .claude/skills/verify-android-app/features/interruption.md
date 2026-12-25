# Interruption

A phone call pauses the music. When the call ends the music resumes, unless the
listener pressed play or pause during the call, from any place. After a call longer
than about a minute it stays paused. Contract: the entries on 一時停止 in
`CONTEXT.md`, and the decisions on
[#271](https://github.com/yasuyuki/funkot-player/issues/271).

Each scenario starts with music playing, receives a real call from the emulator's
modem, answers it, presses, hangs up, and watches for four more seconds.

| Scenario | Presses during the call | After the call |
| --- | --- | --- |
| `no-press` | none | playing |
| `app-play-then-pause` | the app's button, twice | paused |
| `app-play` | the app's button, once | playing |
| `shade-play-then-pause` | the media controls in the shade, twice | paused |
| `shade-play` | the media controls in the shade, once | playing |

Observed: the state of the app's MediaSession, which README names as the direct
indicator. `focus-during-call.txt` in each scenario's folder shows who held the
audio focus.

The shade on Android 13 and later presses through the MediaSession, as the lock
screen does. Headset keys cannot be a scenario: during a call Android sends them
to the phone app only.

Not-run: the notification's own button, used by Android 12 and earlier (the
`verify-audio-focus` model covers it); calls longer than about a minute; audible
output (the emulator runs muted); a phone from any maker; VoIP calls and other apps that take the audio focus.

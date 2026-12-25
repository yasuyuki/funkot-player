# Interruption

A phone call pauses the music. When the call ends the music resumes, unless the
listener pressed play or pause during the call, from any place. After a call longer
than about a minute it stays paused. Whatever was pressed, music that plays after a
call pauses again for the next one. Contract: the entries on 一時停止 in
`CONTEXT.md`, the decisions on
[#271](https://github.com/yasuyuki/funkot-player/issues/271), and
[#273](https://github.com/yasuyuki/funkot-player/issues/273).

Each scenario starts with music playing, receives a real call from the emulator's
modem, answers it, presses, hangs up, and watches for four more seconds. If the
music should play then, a second call follows with no presses: the music must pause
for it and come back after it.

| Scenario | Presses during the call | After the call |
| --- | --- | --- |
| `no-press` | none | playing |
| `app-play-then-pause` | the app's button, twice | paused |
| `app-play` | the app's button, once | playing |
| `app-play-pause-play` | the app's button, three times | playing |
| `app-paused-before-play` | the app's button, once before the call and once during it | playing |
| `shade-play-then-pause` | the media controls in the shade, twice | paused |
| `shade-play` | the media controls in the shade, once | playing |
| `shade-play-pause-play` | the media controls in the shade, three times | playing |

Observed: the state of the app's MediaSession, which README names as the direct
indicator. `focus-during-call.txt` and `focus-during-next-call.txt` in each
scenario's folder show who held the audio focus, and whether the app's request waits.

The shade on Android 13 and later presses through the MediaSession, as the lock
screen does. Headset keys cannot be a scenario: during a call Android sends them
to the phone app only.

Not-run: the notification's own button, used by Android 12 and earlier (the
`verify-audio-focus` model covers it); calls longer than about a minute; audible
output (the emulator runs muted); a phone from any maker; VoIP calls and other apps that take the audio focus.

----------------------------- MODULE StreamSleep -----------------------------
(* When the output stream sleeps while paused, and when it wakes.
   Source with the #272 fix: lib.rs
   flip_paused / record_pause_change, the callback in open_output_stream, the
   audio_thread loop; audio_power.rs. Left out: StreamInvalidated, which asks
   for a reopen while callbacks go on, so the next sleep reports a loss.
   One action = one atomic access or one section that no other thread can see
   half done. Timeouts (1 s awake, 60 s asleep) are a free Tick. *)
EXTENDS Naturals
CONSTANTS MaxPresses, MaxGlitches, MaxLosses
VARIABLES paused, press, wake, stream, dev, err, moved, sounding, flag, cb,
          at, saw, screen, reallyLost, presses, glitches, losses
vars == <<paused, press, wake, stream, dev, err, moved, sounding, flag, cb,
          at, saw, screen, reallyLost, presses, glitches, losses>>

Init ==
  /\ paused = FALSE /\ press = "idle" /\ wake = FALSE
  /\ stream = "running" /\ dev = TRUE /\ err = FALSE /\ moved = TRUE
  /\ sounding = TRUE /\ flag = FALSE /\ cb = "idle"
  /\ at = "wait" /\ saw = FALSE /\ screen = "playing" /\ reallyLost = FALSE
  /\ presses = 0 /\ glitches = 0 /\ losses = 0

(* flip_paused: fetch_xor, the Paused store, the session save, then notify *)
PressFlips ==
  /\ press = "idle" /\ presses < MaxPresses
  /\ presses' = presses + 1 /\ press' = "saving" /\ paused' = ~paused
  /\ screen' = IF ~paused /\ screen # "lost" THEN "paused" ELSE screen
  /\ UNCHANGED <<wake, stream, dev, err, moved, sounding, flag, cb, at, saw, reallyLost, glitches, losses>>
PressNotifies ==
  /\ press = "saving" /\ press' = "idle" /\ wake' = TRUE
  /\ UNCHANGED <<paused, stream, dev, err, moved, sounding, flag, cb, at, saw, screen, reallyLost, presses, glitches, losses>>

(* audio callback: clear the error mark, take the render lock, read `paused`,
   render, then store PHASE and the fade flag. cb # "idle" holds the lock. *)
CallbackRenders ==
  /\ cb = "idle" /\ stream = "running" /\ dev
  /\ moved' = TRUE /\ err' = FALSE
  /\ IF paused /\ ~sounding THEN cb' = "silent" /\ UNCHANGED sounding
     ELSE IF paused THEN cb' = "fading" /\ sounding' \in BOOLEAN
     ELSE cb' = "playing" /\ sounding' = TRUE
  /\ UNCHANGED <<paused, press, wake, stream, dev, flag, at, saw, screen, reallyLost, presses, glitches, losses>>
CallbackReports ==
  /\ cb # "idle" /\ cb' = "idle"
  /\ flag' = (cb = "silent" \/ (paused /\ ~sounding))
  /\ screen' = IF cb = "playing" THEN "playing" ELSE "paused"
  /\ UNCHANGED <<paused, press, wake, stream, dev, err, moved, sounding, at, saw, reallyLost, presses, glitches, losses>>

(* cpal reports an Xrun and keeps running: StreamErrorMark ignores that kind *)
Glitch ==
  /\ stream = "running" /\ dev /\ glitches < MaxGlitches
  /\ glitches' = glitches + 1
  /\ UNCHANGED <<paused, press, wake, stream, dev, err, moved, sounding, flag, cb, at, saw, screen, reallyLost, presses, losses>>
DeviceGoes ==
  /\ dev /\ stream # "none" /\ losses < MaxLosses
  /\ losses' = losses + 1 /\ dev' = FALSE /\ err' = TRUE /\ reallyLost' = TRUE
  /\ UNCHANGED <<paused, press, wake, stream, moved, sounding, flag, cb, at, saw, screen, presses, glitches>>
DeviceReturns ==
  /\ ~dev /\ dev' = TRUE
  /\ UNCHANGED <<paused, press, wake, stream, err, moved, sounding, flag, cb, at, saw, screen, reallyLost, presses, glitches, losses>>

(* audio_thread *)
LooksUp ==
  /\ at = "wait" /\ (stream = "running" /\ dev => moved) \* callbacks run between two looks
  /\ wake' = FALSE /\ saw' = paused /\ at' = "deciding"
  /\ UNCHANGED <<paused, press, stream, dev, err, moved, sounding, flag, cb, screen, reallyLost, presses, glitches, losses>>
Lose == at' = "closing" /\ screen' = "lost"
Stay == at' = "wait" /\ UNCHANGED screen
Rest == UNCHANGED <<paused, press, wake, dev, err, sounding, flag, cb, saw, reallyLost, presses, glitches, losses>>
\* fade_finished: a set flag counts only when read again under the render lock.
Want == saw /\ flag /\ cb = "idle"
WantNot == ~(saw /\ flag) \* neither: the thread waits for the callback
DecidesToSleep ==
  /\ at = "deciding" /\ stream = "running" /\ Want /\ at' = "pausing"
  /\ UNCHANGED <<stream, moved, screen>> /\ Rest
FallsAsleep == \* the lock is free again before stream.pause()
  /\ at = "pausing" /\ stream' = "asleep"
  /\ UNCHANGED moved /\ (IF err THEN Lose ELSE Stay) /\ Rest
StaysAsleep ==
  /\ at = "deciding" /\ stream = "asleep" /\ Want /\ UNCHANGED <<stream, moved>>
  /\ (IF err THEN Lose ELSE Stay) /\ Rest
Wakes ==
  /\ at = "deciding" /\ stream = "asleep" /\ WantNot /\ stream' = "running"
  /\ moved' = FALSE /\ (IF err \/ ~dev THEN Lose ELSE Stay) /\ Rest
KeepsRunning ==
  /\ at = "deciding" /\ stream = "running" /\ WantNot /\ UNCHANGED stream
  /\ moved' = FALSE /\ (IF ~moved /\ (err \/ ~dev) THEN Lose ELSE Stay) /\ Rest
Closes ==
  /\ at = "closing" /\ cb = "idle" /\ at' = "wait" /\ stream' = "none"
  /\ flag' = FALSE /\ err' = FALSE /\ sounding' = FALSE
  /\ UNCHANGED <<paused, press, wake, dev, moved, cb, saw, screen, reallyLost, presses, glitches, losses>>
Reopens ==
  /\ at = "deciding" /\ stream = "none" /\ screen' = "lost" /\ at' = "wait"
  /\ (IF dev THEN stream' \in {"none", "running"} ELSE UNCHANGED stream)
  /\ moved' = FALSE /\ flag' = FALSE
  /\ UNCHANGED <<paused, press, wake, dev, err, sounding, cb, saw, reallyLost, presses, glitches, losses>>

Next == PressFlips \/ PressNotifies \/ CallbackRenders \/ CallbackReports
        \/ Glitch \/ DeviceGoes \/ DeviceReturns \/ LooksUp \/ DecidesToSleep
        \/ FallsAsleep \/ StaysAsleep \/ Wakes \/ KeepsRunning \/ Closes \/ Reopens
Spec == Init /\ [][Next]_vars

Parked == stream = "asleep" /\ at = "wait" /\ ~wake /\ press = "idle" /\ cb = "idle"
\* A device that really went away is the only thing that shows "output lost".
LostMeansLost == screen = "lost" => reallyLost
\* A play press never leaves the output asleep.
PlayWakes == Parked => paused
\* The output only sleeps once the fade-out is finished.
SleepsAfterFade == Parked => ~sounding
\* A device that is gone stays marked until the stream is closed.
LossStaysMarked == ~dev /\ stream # "none" => err
=============================================================================

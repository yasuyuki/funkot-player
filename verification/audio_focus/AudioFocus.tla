------------------------------ MODULE AudioFocus ------------------------------
(* Pausing for a phone call and coming back, on Android (#271).
   PlaybackService.kt handlers run on the main thread, so one handler run is one
   action. The app's button runs on another thread: it flips the pause and
   clears the flag (one action, PressInApp), and the posted sync publishes later
   (Sync). Each "\* FILE:FN | FRAGMENT" comment is checked by
   check_audio_focus.py. *)
EXTENDS Naturals
CONSTANTS
  MaxPresses, MaxCalls,
  \* Whether a press from each place cancels the automatic resume, and whether the
  \* end of a call resumes. WaitsForFocus: a request made during a call stands
  \* until the call ends. The code has all five TRUE; the runner turns each off to
  \* show that a rule breaks.
  AppCancels, SessionCancels, NotificationCancels, CallEndResumes, WaitsForFocus
VARIABLES
  paused,      \* PLAYBACK.paused in Rust
  resumeOwed,  \* pausedForTransientFocus
  registered,  \* hasAudioFocus: Android tells this service when calls start and end
  call,        \* a phone call is going on
  svc,         \* "front" (foreground), "back" (alive, may be reaped), "gone"
  wish,        \* the listener's last press, or "pause" once a long call ended the resume
  pressed,     \* the listener pressed play or pause during this call
  presses, calls
vars == <<paused, resumeOwed, registered, call, svc, wish, pressed, presses, calls>>

TypeOK ==
  /\ paused \in BOOLEAN /\ resumeOwed \in BOOLEAN /\ registered \in BOOLEAN
  /\ call \in BOOLEAN /\ svc \in {"front", "back", "gone"}
  /\ wish \in {"play", "pause"} /\ pressed \in BOOLEAN
  /\ presses \in 0..MaxPresses /\ calls \in 0..MaxCalls

Init ==
  /\ paused = FALSE /\ resumeOwed = FALSE /\ registered = TRUE
  /\ call = FALSE /\ svc = "front" /\ wish = "play" /\ pressed = FALSE
  /\ presses = 0 /\ calls = 0

\* publishState once `paused` is p and the flag is f. During a call Android keeps
\* a request that accepts a delay, and drops any other.
Publish(p, f) ==
  /\ paused' = p /\ resumeOwed' = f
  /\ svc' = IF p THEN "back" ELSE "front"      \* PlaybackService.kt:publishState | leaveForeground(remove = false)
  /\ registered' =
       IF ~p                                   \* PlaybackService.kt:publishState | ensureAudioFocus()
       THEN \/ registered                      \* PlaybackService.kt:ensureAudioFocus | if (hasAudioFocus) return
            \/ ~call                           \* PlaybackService.kt:ensureAudioFocus | hasAudioFocus = manager.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_FAILED
            \/ WaitsForFocus                   \* PlaybackService.kt:ensureAudioFocus | .setAcceptsDelayedFocusGain(true)
       ELSE IF f THEN registered ELSE FALSE    \* PlaybackService.kt:publishState | if (!pausedForTransientFocus) { abandonAudioFocus()

CallStarts ==
  /\ ~call /\ calls < MaxCalls /\ calls' = calls + 1 /\ call' = TRUE
  /\ pressed' = (~paused /\ svc # "front")    \* play in the app, its Sync still to come, counts as during the call
  /\ IF registered /\ ~paused
     THEN Publish(TRUE, TRUE)                  \* PlaybackService.kt:audioFocusListener | if (!currentlyPaused) { pausedForTransientFocus = true applyControlState(onNativeControl(CONTROL_PAUSE))
     ELSE UNCHANGED <<paused, resumeOwed, registered, svc>>
  /\ UNCHANGED <<wish, presses>>

CallEnds ==
  /\ call /\ call' = FALSE /\ pressed' = FALSE
  /\ IF registered /\ resumeOwed /\ CallEndResumes
     THEN /\ paused' = FALSE /\ resumeOwed' = FALSE /\ svc' = "front"  \* PlaybackService.kt:audioFocusListener | if (pausedForTransientFocus) { pausedForTransientFocus = false applyControlState(onNativeControl(CONTROL_PLAY))
          /\ UNCHANGED registered
     ELSE UNCHANGED <<paused, resumeOwed, registered, svc>>
  /\ UNCHANGED <<wish, presses, calls>>

Press(p) ==
  /\ presses < MaxPresses /\ presses' = presses + 1
  /\ wish' = (IF p THEN "pause" ELSE "play") /\ pressed' = call
  /\ UNCHANGED <<call, calls>>
AfterPress(cancels) == IF cancels THEN FALSE ELSE resumeOwed

\* The button in the app. A service that is gone has no flag to clear.
PressInApp ==
  /\ Press(~paused) /\ paused' = ~paused       \* lib.rs:toggle_pause | flip_paused(&playback.paused); service_listener_pressed();
  /\ resumeOwed' = AfterPress(AppCancels)      \* PlaybackService.kt:listenerPressedFrom | instance?.pausedForTransientFocus = false syncFrom(context)
  /\ UNCHANGED <<registered, svc>>

\* Lock screen and headset: play or pause, also when that changes nothing.
PressInSession(p) ==
  /\ Press(p)
  /\ Publish(p, AfterPress(SessionCancels))    \* PlaybackService.kt:setPausedFromSession | svc.pausedForTransientFocus = false svc.applyControlState(onNativeControl(control))

\* The notification's button.
PressInNotification ==
  /\ Press(~paused)
  /\ Publish(~paused, AfterPress(NotificationCancels))  \* PlaybackService.kt:onStartCommand | ACTION_TOGGLE -> { pausedForTransientFocus = false onNativeControl(CONTROL_TOGGLE)

\* The posted half of PressInApp, and every track change.
Sync ==
  /\ Publish(paused, resumeOwed)               \* PlaybackService.kt:syncInPlace | publishState(onNativeControl(CONTROL_QUERY), fromStart = false)
  /\ UNCHANGED <<call, wish, pressed, presses, calls>>

(* Android destroys a service about a minute after it leaves the foreground.
   The flag is a field of the service, so it goes too. By decision (#271) a call
   that long does not resume: from here on the pause is like the listener's own. *)
AndroidStopsService ==
  /\ svc = "back" /\ svc' = "gone"
  /\ wish' = IF paused THEN "pause" ELSE wish  \* playing: the posted Sync starts it again
  /\ registered' = FALSE /\ resumeOwed' = FALSE  \* PlaybackService.kt:onDestroy | abandonAudioFocus() instance = null
  /\ UNCHANGED <<paused, call, pressed, presses, calls>>

Next ==
  \/ CallStarts \/ CallEnds
  \/ PressInApp \/ PressInNotification \/ \E p \in BOOLEAN : PressInSession(p)
  \/ Sync \/ AndroidStopsService
Spec == Init /\ [][Next]_vars

\* After you press pause, or a call outlasts the service, nothing but you starts
\* the music again.
YourPauseStays == wish = "pause" => paused
\* Music that a shorter call interrupted plays again once the call is over.
CallGivesMusicBack == (~call /\ wish = "play") => ~paused
\* During a call music plays only if you pressed play during that call.
CallPausesMusic == (call /\ ~paused) => pressed
=============================================================================

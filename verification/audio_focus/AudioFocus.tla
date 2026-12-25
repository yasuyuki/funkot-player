------------------------------ MODULE AudioFocus ------------------------------
(* Pausing for a phone call and coming back, on Android.
   Source at 3a5d7fe (#271): PlaybackService.kt
   (audioFocusListener, publishState, onStartCommand, setPausedFromSession,
   syncInPlace, onDestroy). Everything here runs on the main thread, so one
   action = one handler run. *)
EXTENDS Naturals
CONSTANTS MaxPresses, MaxCalls
VARIABLES paused, resumeOwed, registered, call, svc, wish, presses, calls
vars == <<paused, resumeOwed, registered, call, svc, wish, presses, calls>>
Init ==
  /\ paused = FALSE /\ resumeOwed = FALSE /\ registered = TRUE
  /\ call = FALSE /\ svc = "front" /\ wish = "play" /\ presses = 0 /\ calls = 0

(* publishState after `paused` became p with the flag at f *)
Publish(p, f) ==
  /\ paused' = p /\ resumeOwed' = f
  /\ svc' = IF p THEN "back" ELSE "front"
  /\ registered' = IF ~p THEN registered \/ ~call   \* denied during a call
                   ELSE IF f THEN registered ELSE FALSE

CallStarts ==
  /\ ~call /\ calls < MaxCalls /\ calls' = calls + 1 /\ call' = TRUE
  /\ IF registered /\ ~paused THEN Publish(TRUE, TRUE)
     ELSE UNCHANGED <<paused, resumeOwed, registered, svc>>
  /\ UNCHANGED <<wish, presses>>
CallEnds ==
  /\ call /\ call' = FALSE
  /\ IF registered /\ resumeOwed
     THEN paused' = FALSE /\ resumeOwed' = FALSE /\ svc' = "front" /\ UNCHANGED registered
     ELSE UNCHANGED <<paused, resumeOwed, registered, svc>>
  /\ UNCHANGED <<wish, presses, calls>>

Press(f) ==
  /\ presses < MaxPresses /\ presses' = presses + 1
  /\ wish' = IF paused THEN "play" ELSE "pause"
  /\ Publish(~paused, f) /\ UNCHANGED <<call, calls>>
\* the app's own button and the lock screen / headset leave the flag alone
PressInAppOrLockScreen == Press(resumeOwed)
\* the notification's button clears it
PressInNotification == Press(FALSE)

(* Android destroys a service about a minute after it leaves the foreground;
   onDestroy abandons the focus and the flag dies with the service object. *)
AndroidStopsService ==
  /\ svc = "back" /\ svc' = "gone" /\ registered' = FALSE /\ resumeOwed' = FALSE
  /\ UNCHANGED <<paused, call, wish, presses, calls>>

Next == CallStarts \/ CallEnds \/ PressInAppOrLockScreen \/ PressInNotification
        \/ AndroidStopsService
Spec == Init /\ [][Next]_vars
\* After you press pause, nothing but you starts the music again.
YourPauseStays == wish = "pause" => paused
\* Music that a call interrupted plays again once the call is over.
CallGivesMusicBack == (~call /\ wish = "play") => ~paused
=============================================================================

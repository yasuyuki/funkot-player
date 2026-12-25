----------------------------- MODULE SleepChart -----------------------------
(* The picture version of StreamSleep: a press with its wake-up call, and one
   audio callback, are each a single step. StreamSleep checks the races inside
   them. *)
CONSTANT Losses
VARIABLES paused, wake, stream, dev, err, sounding, screen, reallyLost
vars == <<paused, wake, stream, dev, err, sounding, screen, reallyLost>>
Init == paused = FALSE /\ wake = FALSE /\ stream = "running" /\ dev = TRUE
        /\ err = FALSE /\ sounding = TRUE /\ screen = "playing" /\ reallyLost = FALSE
Press == /\ paused' = ~paused /\ wake' = TRUE
         /\ screen' = IF ~paused /\ screen # "lost" THEN "paused" ELSE screen
         /\ UNCHANGED <<stream, dev, err, sounding, reallyLost>>
Callback == /\ stream = "running" /\ dev /\ sounding' = ~paused
            /\ screen' = IF paused THEN "paused" ELSE "playing"
            /\ UNCHANGED <<paused, wake, stream, dev, err, reallyLost>>
Glitch == /\ stream = "running" /\ dev /\ ~err /\ err' = TRUE
          /\ UNCHANGED <<paused, wake, stream, dev, sounding, screen, reallyLost>>
DeviceGoes == /\ Losses /\ dev /\ stream # "none" /\ dev' = FALSE /\ err' = TRUE /\ reallyLost' = TRUE
              /\ UNCHANGED <<paused, wake, stream, sounding, screen>>
Lose == stream' = "none" /\ screen' = "lost" /\ err' = FALSE /\ sounding' = FALSE
Keep(s) == stream' = s /\ UNCHANGED <<screen, err, sounding>>
Quiet == paused /\ ~sounding
FallsAsleep == /\ stream = "running" /\ dev /\ Quiet
               /\ (IF err THEN Lose ELSE Keep("asleep")) /\ wake' = FALSE
               /\ UNCHANGED <<paused, dev, reallyLost>>
Wakes == /\ stream = "asleep" /\ ~Quiet /\ wake' = FALSE
         /\ (IF err \/ ~dev THEN Lose ELSE Keep("running"))
         /\ UNCHANGED <<paused, dev, reallyLost>>
NoticesLoss == /\ ~dev /\ stream # "none" /\ (stream = "asleep" => Quiet) /\ Lose
               /\ wake' = FALSE /\ UNCHANGED <<paused, dev, reallyLost>>
Reopens == /\ stream = "none" /\ stream' = "running" /\ dev' = TRUE /\ wake' = FALSE
           /\ reallyLost' = FALSE \* the loss is over
           /\ UNCHANGED <<paused, err, sounding, screen>>
Next == Press \/ Callback \/ Glitch \/ DeviceGoes \/ FallsAsleep \/ Wakes \/ NoticesLoss \/ Reopens
Spec == Init /\ [][Next]_vars
LostMeansLost == (screen = "lost" /\ stream = "none") => reallyLost
PlayWakes == (stream = "asleep" /\ ~wake) => paused
SleepsAfterFade == (stream = "asleep" /\ ~wake) => ~sounding
=============================================================================

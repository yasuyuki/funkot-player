--------------------------- MODULE AudioFocusPort ---------------------------
(* What the player does with the operating system's audio facts, at the port
   boundary (FP-ORCH-010, FP-ORCH-011), for any implementation. AudioFocus.tla
   describes the current Android service and its handlers.

   One action is one fact or one command, in the order the player receives
   them. Left out: an audition that begins while a resumption is owed.

   Break selects a deliberately broken player for the sensitivity check. *)
CONSTANT Break
ASSUME Break \in {"none", "noisy_keeps_owed", "lost_keeps_owed", "audition_ignores"}
VARIABLES
  intent,     \* what the main playback is meant to do
  audition,   \* a transition audition is on
  cancelled,  \* ghost: something other than an interruption stopped playback
  intruded    \* ghost: the output was taken away, and the user has not played since
vars == <<intent, audition, cancelled, intruded>>

Intents == {"ended", "playing", "user_paused", "interrupted_paused"}
TypeOK ==
  /\ intent \in Intents /\ audition \in BOOLEAN
  /\ cancelled \in BOOLEAN /\ intruded \in BOOLEAN
Init == intent = "ended" /\ audition = FALSE /\ cancelled = FALSE /\ intruded = FALSE

Plays ==
  /\ ~audition /\ intent' = "playing" /\ cancelled' = FALSE /\ intruded' = FALSE
  /\ UNCHANGED audition
Pauses ==
  /\ ~audition
  /\ IF intent = "ended" THEN UNCHANGED <<intent, cancelled>>
     ELSE intent' = "user_paused" /\ cancelled' = TRUE
  /\ UNCHANGED <<audition, intruded>>
Toggles == IF intent = "playing" THEN Pauses ELSE Plays
\* A manual Next keeps an owed resumption.
RequestsNext == UNCHANGED vars
Ends ==
  /\ ~audition /\ intent = "playing" /\ intent' = "ended"
  /\ UNCHANGED <<audition, cancelled, intruded>>
\* Before any playback, the main playback waits behind the audition.
Auditions ==
  /\ intent # "interrupted_paused" /\ audition' = TRUE /\ intruded' = FALSE
  /\ intent' = IF intent = "ended" THEN "user_paused" ELSE intent
  /\ UNCHANGED cancelled
AuditionsAfterEnd ==
  /\ intent = "ended" /\ audition' = TRUE /\ intruded' = FALSE
  /\ UNCHANGED <<intent, cancelled>>
Returns ==
  /\ audition /\ audition' = FALSE /\ intent' = "playing"
  /\ cancelled' = FALSE /\ intruded' = FALSE

\* The output is taken away during an audition: it stops and nothing resumes.
StopsAudition ==
  /\ audition' = (Break = "audition_ignores")
  /\ intent' = IF Break = "audition_ignores" THEN intent ELSE "user_paused"
  /\ cancelled' = TRUE /\ intruded' = TRUE
InterruptionBegins ==
  IF audition THEN StopsAudition
  ELSE /\ intent' = IF intent = "playing" THEN "interrupted_paused" ELSE intent
       /\ intruded' = TRUE /\ UNCHANGED <<audition, cancelled>>
InterruptionEnds ==
  /\ IF ~audition /\ intent = "interrupted_paused"
     THEN intent' = "playing" /\ intruded' = FALSE
     ELSE UNCHANGED <<intent, intruded>>
  /\ UNCHANGED <<audition, cancelled>>
StopsForGood ==
  /\ intent' = IF intent = "ended" THEN intent ELSE "user_paused"
  /\ cancelled' = (cancelled \/ intent # "ended") /\ intruded' = TRUE
  /\ UNCHANGED audition
FocusIsLostForGood == IF audition THEN StopsAudition ELSE StopsForGood
OutputIsRemoved ==
  IF audition THEN StopsAudition
  ELSE IF Break = "noisy_keeps_owed" /\ intent = "interrupted_paused"
  THEN cancelled' = TRUE /\ UNCHANGED <<intent, audition, intruded>>
  ELSE StopsForGood
ObservationEnds ==
  /\ IF ~audition /\ intent = "interrupted_paused"
     THEN /\ intent' = IF Break = "lost_keeps_owed" THEN intent ELSE "user_paused"
          /\ cancelled' = TRUE
     ELSE UNCHANGED <<intent, cancelled>>
  /\ UNCHANGED <<audition, intruded>>

Next ==
  \/ Plays \/ Pauses \/ Toggles \/ RequestsNext \/ Ends
  \/ Auditions \/ AuditionsAfterEnd \/ Returns
  \/ InterruptionBegins \/ InterruptionEnds \/ FocusIsLostForGood
  \/ OutputIsRemoved \/ ObservationEnds
Spec == Init /\ [][Next]_vars

\* Only an interruption leaves a resumption owed, and only until something else cancels it.
CancelledNeverResumes ==
  (cancelled /\ ~audition) => intent \notin {"playing", "interrupted_paused"}
\* Once the output is taken away, nothing sounds until the user plays again.
NothingSoundsWithoutOutput == intruded => (~audition /\ intent # "playing")
=============================================================================

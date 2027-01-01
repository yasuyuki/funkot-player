--------------------------- MODULE ManualNextPort ---------------------------
(* A manual Next request at the port boundary (FP-ORCH-005), for any
   implementation. ManualNext.tla refines one implementation down to its atomic
   steps; nothing here names a lock, a flag or a thread.

   A request is waiting until the next item is ready and, in a pause, until the
   old item has faded out. It is sent once the engine has it. While paused the
   switch happens at once and there is no sent step.

   Left out: audition, which refuses the request, and a finished playback order.

   Break selects a deliberately broken player for the sensitivity check. *)
EXTENDS Integers
CONSTANTS MaxIndex, Break
ASSUME Break \in {"none", "keeps_request", "applies_twice", "next_resumes"}
VARIABLES
  cur,      \* position of the item that plays
  ready,    \* the next item is ready
  req,      \* "none", "waiting" or "sent"
  reqFor,   \* position at which the open request was accepted
  paused,
  faded,    \* the output has become silent since the last pause
  out,      \* "off" (not started or failed), "up" or "lost"
  owed,     \* ghost: accepted requests minus the items they may still skip
  resumed   \* ghost: a Next request has started playback
vars == <<cur, ready, req, reqFor, paused, faded, out, owed, resumed>>

TypeOK ==
  /\ cur \in 0..(MaxIndex + 1) /\ reqFor \in 0..(MaxIndex + 1)
  /\ ready \in BOOLEAN /\ req \in {"none", "waiting", "sent"}
  /\ paused \in BOOLEAN /\ faded \in BOOLEAN /\ out \in {"off", "up", "lost"}
  /\ owed \in -1..1 /\ resumed \in BOOLEAN

Init ==
  /\ cur = 0 /\ ready = FALSE /\ req = "none" /\ reqFor = 0
  /\ paused = FALSE /\ faded = FALSE /\ out = "off"
  /\ owed = 0 /\ resumed = FALSE

Starts ==
  /\ out = "off" /\ out' = "up" /\ cur' = 0 /\ ready' = FALSE /\ req' = "none"
  /\ paused' = FALSE /\ faded' = FALSE /\ owed' = 0 /\ UNCHANGED <<reqFor, resumed>>
Stops ==
  /\ out' = "off" /\ req' = "none" /\ owed' = 0
  /\ UNCHANGED <<cur, ready, reqFor, paused, faded, resumed>>
LosesOutput ==
  /\ out = "up" /\ out' = "lost"
  /\ \/ UNCHANGED <<req, owed>>
     \/ req = "waiting" /\ req' = "none" /\ owed' = 0
  /\ UNCHANGED <<cur, ready, reqFor, paused, faded, resumed>>
GetsOutputBack ==
  /\ out = "lost" /\ out' = "up" /\ faded' = FALSE
  /\ UNCHANGED <<cur, ready, req, reqFor, paused, owed, resumed>>

NextBecomesReady ==
  /\ out # "off" /\ ~ready /\ ready' = TRUE
  /\ UNCHANGED <<cur, req, reqFor, paused, faded, out, owed, resumed>>
Fades ==
  /\ out = "up" /\ paused /\ faded' = TRUE
  /\ UNCHANGED <<cur, ready, req, reqFor, paused, out, owed, resumed>>
SetsPause(p) ==
  /\ out # "off" /\ paused' = p /\ faded' = (faded /\ p = paused)
  /\ UNCHANGED <<cur, ready, req, reqFor, out, owed, resumed>>

\* The next item becomes the current one and closes the open request.
Moves ==
  /\ cur <= MaxIndex /\ cur' = cur + 1 /\ ready' = FALSE
  /\ req' = IF Break = "keeps_request" THEN req ELSE "none"

PressIsDiscarded == out # "up" /\ UNCHANGED vars
PressIsIgnored == out = "up" /\ req # "none" /\ UNCHANGED vars
\* While playing, the player may also wait for a reason of its own.
PressWaits ==
  /\ out = "up" /\ req = "none" /\ ~(paused /\ faded /\ ready)
  /\ req' = "waiting" /\ reqFor' = cur /\ owed' = 1
  /\ UNCHANGED <<cur, ready, paused, faded, out, resumed>>
PressIsSent ==
  /\ out = "up" /\ req = "none" /\ ~paused /\ ready
  /\ req' = "sent" /\ reqFor' = cur /\ owed' = 1
  /\ UNCHANGED <<cur, ready, paused, faded, out, resumed>>
PressSwitches ==
  /\ out = "up" /\ req = "none" /\ paused /\ faded /\ ready
  /\ Moves /\ reqFor' = cur /\ owed' = 0
  /\ paused' = (Break # "next_resumes") /\ resumed' = (resumed \/ Break = "next_resumes")
  /\ UNCHANGED <<faded, out>>

WaitingIsSent ==
  /\ out = "up" /\ req = "waiting" /\ ~paused /\ ready /\ req' = "sent"
  /\ UNCHANGED <<cur, ready, reqFor, paused, faded, out, owed, resumed>>
WaitingSwitches ==
  /\ out = "up" /\ req = "waiting" /\ paused /\ faded /\ ready
  /\ Moves /\ owed' = owed - 1 /\ UNCHANGED <<reqFor, paused, faded, out, resumed>>
SentTakesEffect ==
  /\ out = "up" /\ req = "sent" /\ ~paused
  /\ IF Break = "applies_twice"
     THEN cur <= MaxIndex /\ cur' = cur + 1 /\ owed' = owed - 1 /\ UNCHANGED <<req, ready>>
     ELSE Moves /\ owed' = owed - 1
  /\ UNCHANGED <<reqFor, paused, faded, out, resumed>>

\* The item ends by itself. An open request has nothing left to skip.
ItemEnds ==
  /\ out = "up" /\ ~paused /\ Moves /\ owed' = 0
  /\ UNCHANGED <<reqFor, paused, faded, out, resumed>>
\* A saved change of what plays next discards what the engine was sent.
NextIsReplaced ==
  /\ ready' = FALSE
  /\ IF req = "sent" THEN req' = "none" /\ owed' = 0 ELSE UNCHANGED <<req, owed>>
  /\ UNCHANGED <<cur, reqFor, paused, faded, out, resumed>>

Press == PressIsDiscarded \/ PressIsIgnored \/ PressWaits \/ PressIsSent \/ PressSwitches
Next ==
  \/ Starts \/ Stops \/ LosesOutput \/ GetsOutputBack
  \/ NextBecomesReady \/ Fades \/ \E p \in BOOLEAN : SetsPause(p)
  \/ (cur < MaxIndex /\ (Press \/ WaitingIsSent \/ WaitingSwitches \/ SentTakesEffect \/ ItemEnds))
  \/ NextIsReplaced
Spec == Init /\ [][Next]_vars

\* A request only ever concerns the item it was made on.
RequestEndsWithItsItem == req # "none" => reqFor = cur
\* Broken: one press skips two items.
OneItemPerRequest == owed >= 0
\* Broken: Next while paused starts playing.
NextKeepsPause == ~resumed
=============================================================================

--------------------------- MODULE StreamSleepPort ---------------------------
(* When the output sleeps, wakes, reopens and counts as lost, at the port
   boundary (FP-ORCH-012, FP-AUD-004), for any implementation. StreamSleep.tla
   describes the threads of the current one.

   Time is free: the player may look at the output at any moment. An error
   from a dormant output starts reopening in the same step, because no
   callback runs that could report it later.

   Break selects a deliberately broken player for the sensitivity check. *)
EXTENDS Naturals
CONSTANTS MaxGen, Break
ASSUME Break \in {"none", "sleeps_early", "ignores_dormant_error",
                  "play_leaves_asleep", "lost_before_reopening"}
VARIABLES
  paused,
  gen,      \* number of the current fade; a pause, a play or a reopen starts a new one
  silent,   \* number of the last fade that became silent, 0 for none
  stream,   \* "none", "running" or "asleep"
  out,      \* what the user sees: "ok", "reopening" or "lost"
  canOpen,  \* the device can be opened
  failed,   \* ghost: reopening has failed since the last callback
  ignored   \* ghost: an error from a dormant output has started nothing
vars == <<paused, gen, silent, stream, out, canOpen, failed, ignored>>

TypeOK ==
  /\ paused \in BOOLEAN /\ gen \in 1..(MaxGen + 1) /\ silent \in 0..(MaxGen + 1)
  /\ stream \in {"none", "running", "asleep"} /\ out \in {"ok", "reopening", "lost"}
  /\ canOpen \in BOOLEAN /\ failed \in BOOLEAN /\ ignored \in BOOLEAN
Init ==
  /\ paused = FALSE /\ gen = 1 /\ silent = 0 /\ stream = "running" /\ out = "ok"
  /\ canOpen = TRUE /\ failed = FALSE /\ ignored = FALSE

SetsPause(p) ==
  /\ gen <= MaxGen /\ paused' = p
  /\ gen' = IF p = paused THEN gen ELSE gen + 1
  /\ stream' = IF ~p /\ stream = "asleep" /\ Break # "play_leaves_asleep"
               THEN "running" ELSE stream
  /\ UNCHANGED <<silent, out, canOpen, failed, ignored>>

\* A callback proves that the output works. In a pause it may finish the fade.
Callback ==
  /\ stream = "running"
  /\ silent' \in IF paused THEN {silent, gen} ELSE {silent}
  /\ out' = "ok" /\ failed' = FALSE
  /\ UNCHANGED <<paused, gen, stream, canOpen, ignored>>

CanSleep == paused /\ stream # "none" /\ (silent = gen \/ Break = "sleeps_early")
Sleeps ==
  /\ CanSleep /\ stream' = "asleep"
  /\ UNCHANGED <<paused, gen, silent, out, canOpen, failed, ignored>>

\* The player has given the old stream up and is about to open a new one.
BeginsReopening ==
  /\ stream' = "none"
  /\ out' = IF out = "lost" \/ Break = "lost_before_reopening" THEN "lost" ELSE "reopening"
DormantError ==
  /\ stream = "asleep"
  /\ IF Break = "ignores_dormant_error"
     THEN ignored' = TRUE /\ UNCHANGED <<stream, out>>
     ELSE BeginsReopening /\ UNCHANGED ignored
  /\ UNCHANGED <<paused, gen, silent, canOpen, failed>>
GivesUpStream ==
  /\ stream = "running" /\ BeginsReopening
  /\ UNCHANGED <<paused, gen, silent, canOpen, failed, ignored>>
ReopeningWorks ==
  /\ gen <= MaxGen /\ stream = "none" /\ canOpen
  /\ stream' = "running" /\ gen' = gen + 1
  /\ out' \in IF out = "lost" THEN {"lost", "reopening"} ELSE {"reopening", "ok"}
  /\ UNCHANGED <<paused, silent, canOpen, failed, ignored>>
ReopeningFails ==
  /\ stream = "none" /\ ~canOpen /\ out' = "lost" /\ failed' = TRUE
  /\ UNCHANGED <<paused, gen, silent, stream, canOpen, ignored>>
DeviceChanges(up) ==
  /\ canOpen' = up
  /\ UNCHANGED <<paused, gen, silent, stream, out, failed, ignored>>

Next ==
  \/ \E p \in BOOLEAN : SetsPause(p) \/ DeviceChanges(p)
  \/ Callback \/ Sleeps \/ DormantError \/ GivesUpStream
  \/ ReopeningWorks \/ ReopeningFails
Spec == Init /\ [][Next]_vars

LostOnlyAfterFailure == out = "lost" => failed
PlayWakes == stream = "asleep" => paused
SleepsAfterFade == stream = "asleep" => silent = gen
DormantErrorActs == ~ignored
=============================================================================

------------------------- MODULE StreamSleepPortTrace -------------------------
(* Replays a recorded control trace on StreamSleepPort. The model begins with
   an open output, so nothing is compared before the player starts. *)
EXTENDS StreamSleepPort, TraceSteps
allVars == <<vars, traceVars>>

Failing == E.op = "audio_error" /\ E.error \in {"other", "stream_invalidated"}
Pressing == E.op \in Presses /\ ~Refused
Reopening == ReopeningWorks \/ ReopeningFails
MustStep ==
  \/ Pressing \/ Renders \/ (E.op = "audio_sleep" /\ ~Refused)
  \/ (Failing /\ stream = "asleep") \/ (E.op = "fault" /\ E.port = "open")

Enter ==
  \/ Pressing /\ SetsPause(IF E.op = "toggle" THEN ~paused ELSE E.op = "pause")
  \/ Renders /\ Callback
  \/ E.op = "audio_sleep" /\ ~Refused /\ Sleeps
  \/ Failing /\ DormantError
  \/ E.op = "fault" /\ E.port = "open" /\ DeviceChanges(~E.enabled)
  \/ E.op = "advance" /\ (GivesUpStream \/ Reopening)
\* An unrecovered error can precede the sleep that makes it actionable.
ErrorAtSleep == E.op = "audio_sleep" /\ ~Refused /\ E.pendingError
Continue == \/ (Failing \/ E.op = "advance" \/ ErrorAtSleep) /\ Reopening
            \/ ErrorAtSleep /\ DormantError

\* The player refuses only what the model cannot do either.
RefusalFits ==
  Refused => CASE E.op = "audio_pull" -> stream # "running"
               [] E.op = "audio_sleep" -> ~CanSleep
               [] OTHER -> TRUE
Observed ==
  Alive =>
    /\ paused = Paused /\ RefusalFits
    /\ (ErrorAtSleep => stream # "asleep")
    /\ IF stream = "asleep" THEN E.output = "suspended_paused"
       ELSE E.output = IF out = "ok" THEN "running" ELSE out

TraceNext ==
  \/ Enters(Enter) \/ Continues(Continue)
  \/ Completes(~MustStep, Observed) /\ UNCHANGED vars
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

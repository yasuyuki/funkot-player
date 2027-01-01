------------------------- MODULE ManualNextPortTrace -------------------------
(* Replays a recorded control trace on ManualNextPort. An output counts as
   back when the player shows it, which is at a callback. *)
EXTENDS ManualNextPort, TraceSteps
allVars == <<vars, traceVars>>

Starting == E.op = "start" \/ (E.op = "play" /\ out = "off")
Pressing == E.op \in Presses /\ ~Starting /\ ~Refused
MustStep ==
  ~Refused /\ (Starting \/ Pressing \/ E.op \in {"next", "switch_source", "transition_ended"})

Rendering ==
  GetsOutputBack \/ Fades \/ WaitingIsSent \/ WaitingSwitches \/ SentTakesEffect
Enter ==
  /\ ~Refused
  /\ \/ Starting /\ Starts
     \/ Pressing /\ SetsPause(IF E.op = "toggle" THEN ~paused ELSE E.op = "pause")
     \/ E.op = "next" /\
          CASE E.outcome = "discarded" -> PressIsDiscarded
            [] E.outcome = "ignored" -> PressIsIgnored
            [] E.outcome = "waiting" -> PressWaits
            [] E.outcome = "sent" -> PressIsSent \/ PressSwitches
     \/ Renders /\ Rendering
     \/ E.op = "switch_source" /\ NextIsReplaced
     \/ E.op = "transition_ended" /\ ItemEnds
     \/ E.op = "advance" /\ LosesOutput
Continue == Renders /\ Rendering

Observed ==
  /\ (out = "off") = ~Alive
  /\ Alive =>
       /\ cur = E.index /\ paused = Paused
       /\ (req = "waiting") = E.pending /\ (req = "sent") = E.in_flight
       /\ (out = "lost") = (E.phase = "disconnected")

TraceNext ==
  \/ Enters(Enter) \/ Continues(Continue)
  \/ InBackground(NextBecomesReady)
  \/ Completes(~MustStep, Observed) /\ UNCHANGED vars
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

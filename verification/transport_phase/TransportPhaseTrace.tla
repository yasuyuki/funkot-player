------------------------- MODULE TransportPhaseTrace -------------------------
(* Replays a recorded control trace on TransportPhase. *)
EXTENDS TransportPhase, TraceSteps
allVars == <<vars, traceVars>>

Starting == E.op = "start" \/ (E.op = "play" /\ tpc = "none")
Pressing == E.op \in Presses /\ ~Starting /\ ~Refused
Rendering == Renders \/ (E.op = "ended" /\ ~Refused)

Enter ==
  \/ Starting /\ StartPublishesStarting
  \/ Pressing /\ (IF E.op = "toggle" THEN PressToggle ELSE PressSet(E.op = "pause"))
  \/ Rendering /\ CallbackRenders
  \/ E.op = "advance" /\ (WatchdogLosesStream \/ WatchdogSeesNoStream)
Continue ==
  \/ StartSpawnsAudioThread \/ SetupFails \/ EnginePublished
  \/ FirstOpenSucceeds \/ FirstOpenFails
  \/ ToggleResumesEngine \/ ToggleFlips \/ SetResumesEngine \/ SetSwaps \/ PauseReadsPhase
  \/ CallbackPausesFinished \/ CallbackStoresPhase
  \/ WatchdogDropsStream
  \/ E.op = "advance" /\ (WatchdogSeesNoStream \/ ReopenSucceeds \/ ReopenFails)

Settled ==
  /\ spc # "phased" /\ tpc \in {"none", "loop", "dead"}
  /\ cpc = "idle" /\ kpc = "idle"
Observed ==
  /\ phase = E.phase
  /\ Alive => paused = Paused /\ finished = E.finished
  /\ Starting /\ begun => (Refused <=> tpc = "dead")

TraceNext ==
  \/ Enters(Enter) \/ Continues(Continue)
  \/ Completes(Refused \/ ~(Starting \/ Pressing \/ Rendering), Settled /\ Observed)
     /\ UNCHANGED vars
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

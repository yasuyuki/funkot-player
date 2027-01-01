------------------------- MODULE AudioFocusPortTrace -------------------------
(* Replays a recorded control trace on AudioFocusPort. *)
EXTENDS AudioFocusPort, TraceSteps
allVars == <<vars, traceVars>>

Neutral == {"audio_pull", "observe", "observation_started", "observation_delayed"}
Step ==
  CASE E.op \in {"start", "play", "resume"} -> Plays
    [] E.op = "pause" -> Pauses
    [] E.op = "toggle" -> Toggles
    [] E.op = "next" -> RequestsNext
    [] E.op = "ended" -> Ends
    [] E.op = "audition" -> Auditions \/ AuditionsAfterEnd
    [] E.op = "resume_autodj" -> Returns
    [] E.op = "interruption_began" -> InterruptionBegins
    [] E.op = "interruption_ended" -> InterruptionEnds
    [] E.op = "focus_lost_permanently" -> FocusIsLostForGood
    [] E.op = "output_became_noisy" -> OutputIsRemoved
    [] E.op \in {"observation_failed", "observation_lost"} -> ObservationEnds

Observed == intent = E.intent /\ audition = (E.audition = "auditioning")

TraceNext ==
  \/ Enters(~Refused /\ E.op \notin Neutral /\ Step)
  \/ Completes(Refused \/ E.op \in Neutral, Observed) /\ UNCHANGED vars
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

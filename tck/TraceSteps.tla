---------------------------- MODULE TraceSteps ----------------------------
(* Replays recorded control commands on a model. trace_validation.py writes
   TraceData, where Traces is a sequence of traces and each event is a record
   of a command, its outcome and the snapshot after it.

   One command is Enters, any number of Continues, and Completes. A trace is
   a behaviour of the model exactly when TLC reaches its end, so that TLC
   reports NotAccepted as violated for a trace that the model accepts. *)
EXTENDS Naturals, Sequences, TraceData
VARIABLES
  trace,  \* which trace is replayed
  at,     \* number of completed commands
  begun   \* the model has made a step for the next command
traceVars == <<trace, at, begun>>

TraceInit == trace \in DOMAIN Traces /\ at = 0 /\ begun = FALSE
Left == at < Len(Traces[trace])
E == Traces[trace][at + 1]

Enters(Step) == Left /\ ~begun /\ Step /\ begun' = TRUE /\ UNCHANGED <<trace, at>>
Continues(Step) == begun /\ Step /\ UNCHANGED traceVars
\* A step that no command causes.
InBackground(Step) == Left /\ Step /\ UNCHANGED traceVars
\* mayDoNothing: the command is allowed to leave the model as it is.
Completes(mayDoNothing, observed) ==
  /\ Left /\ (begun \/ mayDoNothing) /\ observed
  /\ at' = at + 1 /\ begun' = FALSE /\ UNCHANGED trace

NotAccepted == Left

Refused == E.outcome = "rejected"
Presses == {"play", "pause", "resume", "toggle"}
\* The callback ran and had the render lock.
Renders == E.op = "audio_pull" /\ E.outcome = "accepted" /\ ~E.missed
Alive == E.phase \notin {"idle", "failed"}
Paused == E.intent # "playing"
=============================================================================

-------------------------- MODULE SourceSwitchTrace --------------------------
(* Replays a recorded control trace on SourceSwitch. Source 0 is the model's
   "normal" and source 1 its "playlist". The model begins while the first item
   plays, and it bounds a trace to two switches, one crash and one new item
   per process. *)
EXTENDS SourceSwitch, TraceSteps
allVars == <<vars, traceVars>>

Name(source) == IF source = 0 THEN "normal" ELSE "playlist"
Switching == E.op = "switch_source"
Restarting == E.op = "start" /\ s.up /\ ~s.configured
ChangesItem == E.op \in {"audio_pull", "transition_ended", "next"} /\ ~Refused

Loads ==
  \/ \E epoch \in DOMAIN s.sourceGenerations : Reserve(epoch)
  \/ Capture \/ Admit \/ LoaderComplete \/ DeliverReady
Enter ==
  \/ Switching /\ \E request \in Requests : Begin("Switch", None, request, Target(s.live))
  \/ ChangesItem /\ CoreStart
  \/ E.op = "crash_restart" /\ Crash
Continue ==
  \/ Fence \/ CoreCommit \/ Receipt \/ Reply \/ ObserveCurrent \/ RestartProcess
  \/ Rename /\ ~Refused
  \/ PersistFailure /\ Refused
  \/ Publish
NoAudit == requestAudit' = None /\ startupAudit' = None

Observed ==
  /\ Idle /\ CurrentMatches
  /\ s.live.active = Name(E.source) /\ s.disk.active = Name(E.source)
  /\ Alive /\ s.core # -1 =>
       /\ Name(E.current_source) = IF s.core = 1 THEN s.claim.source ELSE "normal"
       /\ E.index = IF s.core = 1 /\ s.incarnation = 0 THEN 1 ELSE 0
  /\ E.phase = "playing" => s.core # -1

TraceNext ==
  \/ Enters(Enter /\ NoAudit) \/ Continues(Continue /\ NoAudit)
  \/ InBackground(Loads /\ NoAudit)
  \/ Enters(Restarting /\ NormalizeStartup(TRUE))
  \/ Completes(~(Switching \/ Restarting \/ E.op = "crash_restart"), Observed)
     /\ UNCHANGED vars
FirstItemPlays == s.core = 0 /\ s.live.current.source = "normal"
TraceSpec == Init /\ FirstItemPlays /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

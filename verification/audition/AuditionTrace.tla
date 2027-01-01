---------------------------- MODULE AuditionTrace ----------------------------
(* Replays a recorded control trace on Audition. The model begins with a main
   engine, so nothing is compared before the player starts. *)
EXTENDS Audition, TraceSteps
allVars == <<vars, traceVars>>

Listening == E.op \in {"audition", "audition_again"}
Toggling == E.op = "toggle" /\ ~Refused
Returning == E.op = "resume_autodj" /\ ~Refused

Enter ==
  \/ Listening /\ \E r \in Req : Listen(r)
  \/ Returning /\ PressResume
  \/ E.op \in Presses /\ ~Refused /\ PressPause
Continue ==
  \/ \E r \in Req :
       \/ BeginDecode(r) \/ EndDecode(r)
       \/ Refused /\ PrepareFails(r)
       \/ ~Refused /\ RaiseAuditioning(r)
       \/ SwapInAudition(r) \/ UnmuteAudition(r) \/ EndPreparing(r)
  \/ ResumeMutes \/ ResumeClearsAuditioning \/ ResumeTakesAudition \/ ResumeUnmutes
  \/ PauseFlips

Observed ==
  Alive =>
    /\ auditioning = (E.audition = "auditioning")
    /\ (installed # 0) = E.auditionEngine
    /\ MainAudible = (E.audition = "idle" /\ ~Paused)
    /\ E.mainMoved => installed = 0

TraceNext ==
  \/ Enters(Enter) \/ Continues(Continue)
  \/ Completes(Refused \/ ~(Listening \/ Toggling \/ Returning), ~CommandBusy /\ Observed)
     /\ UNCHANGED vars
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
=============================================================================

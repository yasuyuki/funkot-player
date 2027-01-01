--------------------- MODULE LibraryListPortTrace ---------------------
EXTENDS LibraryListPort, TraceSteps
allVars == <<vars, traceVars>>
Enter ==
    /\ E.outcome = IF E.op = "observe" THEN "snapshot" ELSE
                       IF Fails(E.op) THEN "rejected" ELSE "accepted"
    /\ E.actor = IF E.op \in Analysis THEN "analysis" ELSE
                    IF E.op \in Edits \cup {"reset_analysis","startup"} THEN "store" ELSE "control"
    /\ s' = Result(E.op,E.enabled)
Observed ==
    /\ E.lib.scanId = s.scanId /\ E.lib.published = s.published
    /\ E.lib.revision = s.rows.revision /\ E.lib.labels = s.rows.labels
    /\ E.lib.bars = s.rows.bars /\ E.lib.baseline = s.baseline
    /\ E.lib.first_seen = s.first_seen /\ E.lib.added_order = s.added_order
    /\ E.lib.failed = s.failed /\ E.lib.analyzed = s.analyzed /\ E.lib.marker = s.marker
    /\ E.lib.busy = s.busy /\ E.lib.attempts = s.attempts
TraceNext == Enters(Enter) \/ (Completes(FALSE,Observed) /\ UNCHANGED vars)
TraceSpec == Init /\ TraceInit /\ [][TraceNext]_allVars
========================================================================

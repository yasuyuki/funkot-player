------------------------ MODULE LibraryListPort ------------------------
(* Two opaque rows. Each scan captures revisions before yielding; replies
   can arrive after a newer scan or any number of edits. The state space
   bound is only for the standalone check. Replay uses the entire trace. *)
EXTENDS Naturals, Sequences
CONSTANT Break
VARIABLE s
vars == <<s>>

Initial == [revision |-> <<0,0>>, labels |-> <<0,0>>, bars |-> 0]
Init == s = [rows |-> Initial, saved |-> Initial, undo |-> <<>>,
             scanId |-> 0, replies |-> <<>>, published |-> 0, stale |-> FALSE,
             baseline |-> FALSE, readable |-> FALSE, unavailable |-> FALSE,
             first_seen |-> FALSE, added_order |-> 0,
             queued |-> FALSE, busy |-> 0, attempts |-> 0, failed |-> FALSE,
             analyzed |-> FALSE, cold |-> FALSE, marker |-> FALSE]

Scans == {"scan_begin","scan_partial","scan_empty"}
Edits == {"label","folder_label","undo_label","bars"}
Analysis == {"analysis_claim","analysis_fail","analysis_done"}
Ops == Scans \cup Edits \cup Analysis \cup {"scan_publish","reset_analysis","startup"}
Fails(op) ==
    \/ op \in Scans /\ (s.unavailable \/ op = "scan_partial")
    \/ op = "scan_publish" /\ s.replies = <<>>
    \/ op = "undo_label" /\ s.undo = <<>>
    \/ op = "analysis_claim" /\ (~s.queued \/ s.busy = 1)
    \/ op \in {"analysis_fail","analysis_done"} /\ s.busy = 0
    \/ op = "startup" /\ s.busy = 1

Scan(op) ==
    LET n == s.scanId + 1 IN
    IF Fails(op) THEN
        [s EXCEPT !.scanId = n, !.baseline = @ \/ Break = "false_baseline"]
    ELSE IF op = "scan_empty" THEN
        [s EXCEPT !.scanId = n, !.baseline = TRUE, !.readable = TRUE,
                  !.first_seen = FALSE, !.added_order = 0]
    ELSE
        [s EXCEPT !.scanId = n, !.baseline = TRUE, !.readable = TRUE,
                  !.first_seen = IF s.added_order = 0 THEN s.baseline ELSE @,
                  !.added_order = 1,
                  !.replies = Append(@, [id |-> n, rows |-> s.rows]),
                  !.queued = @ \/ (~s.cold /\ ~s.analyzed), !.cold = FALSE]

Edit(op) ==
    LET n == s.saved.revision[1] + 1
        batch == op \in {"folder_label","undo_label"}
        labels == CASE op = "label" -> <<1,s.saved.labels[2]>>
                    [] op = "folder_label" -> <<2,2>>
                    [] op = "undo_label" -> s.undo
                    [] OTHER -> s.saved.labels
        new == [revision |-> <<n,IF batch THEN n ELSE s.saved.revision[2]>>,
                labels |-> labels, bars |-> IF op = "bars" THEN 32 ELSE s.saved.bars]
    IN [s EXCEPT !.rows = new, !.saved = new,
                 !.undo = CASE op = "folder_label" -> s.saved.labels
                            [] op = "undo_label" -> <<>>
                            [] OTHER -> @]

Publish ==
    LET r == Head(s.replies)
        latest == r.id = s.scanId
        apply == latest \/ Break = "old_scan"
        keep(i) == ~apply \/ (Break # "stale_row" /\ r.rows.revision[i] < s.rows.revision[i])
        labels == [i \in 1..2 |-> IF keep(i) THEN s.rows.labels[i] ELSE r.rows.labels[i]]
    IN [s EXCEPT !.replies = Tail(@), !.stale = apply /\ ~latest,
                 !.published = IF apply THEN r.id ELSE @,
                 !.rows.labels = labels, !.rows.bars = IF keep(1) THEN @ ELSE r.rows.bars]

Result(op,enabled) ==
    CASE op \in Scans -> Scan(op)
      [] Fails(op) /\ op \notin Scans -> s
      [] ~Fails(op) /\ op \in Edits -> Edit(op)
      [] ~Fails(op) /\ op = "scan_publish" -> Publish
      [] ~Fails(op) /\ op = "analysis_claim" ->
           [s EXCEPT !.queued = FALSE, !.busy = 1, !.attempts = @ + 1]
      [] ~Fails(op) /\ op \in {"analysis_fail","analysis_done"} ->
           [s EXCEPT !.busy = 0, !.failed = op = "analysis_fail", !.analyzed = op = "analysis_done"]
      [] op = "reset_analysis" -> [s EXCEPT !.marker = TRUE]
      [] op = "startup" /\ ~Fails(op) ->
           [s EXCEPT !.marker = FALSE, !.cold = s.marker, !.queued = @ /\ ~s.marker,
                     !.analyzed = @ /\ ~s.marker, !.failed = @ /\ ~s.marker]
      [] op = "fault" -> [s EXCEPT !.unavailable = enabled]
      [] op = "observe" -> s

(* Two overlapping scans, a saved edit and a delayed delivery suffice to
   witness either stale-publication defect. The replay has no such bound. *)
Next == \E op \in Ops :
    /\ s.scanId < 2 \/ op \notin Scans
    /\ s.rows.revision[1] < 2 \/ op \notin Edits
    /\ s' = Result(op,FALSE)
Spec == Init /\ [][Next]_vars
SavedEditsStay == s.rows = s.saved
CurrentScanOnly == ~s.stale
BaselineNeedsRead == s.baseline = s.readable
NoSpontaneousRetry == s.attempts <= s.scanId
========================================================================

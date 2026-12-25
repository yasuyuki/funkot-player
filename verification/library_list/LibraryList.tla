----------------------------- MODULE LibraryList -----------------------------
(* The library list on screen: rescans, background analysis and your edits.
   Source at 3a5d7fe (#270):
   state.svelte.ts  doRefreshLibrary, #reloadLibraryQuiet, doSetLabel, the analysis-progress / analysis-done listeners
   lib.rs           refresh_library, spawn_analysis_worker, set_label
   "old" is listed and not yet analyzed; "new" may be added while the worker
   runs. The label is on "old". Left out: failed scans and saves, folder
   labels, bars, tags, arrivals, 250 ms progress batching, several workers.
   FreshLabels = TRUE lets the worker read labels per track instead of once;
   it is not the code, it exposes the second way a label is lost. *)
CONSTANTS Edits, Adds, FreshLabels
Tracks == {"old", "new"}
VARIABLES files, done, label,           \* on disk
          list, shownDone, shownLabel,  \* on screen
          busy, reply,                  \* #libraryBusy and the scan under way
          worker, todo, wlabel, finished, \* ANALYZING, its list, its labels, unread analysis-done
          asked,                        \* ghost: tracks a rescan found unanalyzed
          edit, owed, rescans
disk == <<files, done, label>>
shown == <<list, shownDone, shownLabel>>
work == <<worker, todo, wlabel, finished>>
vars == <<disk, shown, busy, reply, work, asked, edit, owed, rescans>>
Nothing == [files |-> {}, done |-> {}, label |-> FALSE]
Init == /\ files = {"old"} /\ done = {} /\ label = FALSE
        /\ list = {"old"} /\ shownDone = {} /\ shownLabel = FALSE
        /\ busy = "no" /\ reply = Nothing
        /\ worker = FALSE /\ todo = {} /\ wlabel = FALSE /\ finished = FALSE
        /\ asked = {} /\ edit = "none" /\ owed = FALSE /\ rescans = 0

SongArrives == /\ Adds /\ files = {"old"} /\ worker /\ files' = Tracks /\ owed' = TRUE
               /\ UNCHANGED <<done, label, shown, busy, reply, work, asked, edit, rescans>>
RescanStarts == /\ busy = "no" /\ (rescans = 0 \/ owed) /\ rescans' = 1
                /\ busy' = "rescan" /\ owed' = FALSE
                /\ UNCHANGED <<disk, shown, reply, work, asked, edit>>
ScanReads == /\ busy \in {"rescan", "reload"}
             /\ reply' = [files |-> files, done |-> done, label |-> label]
             /\ busy' = IF busy = "rescan" THEN "scanned" ELSE "replying"
             /\ asked' = IF busy = "rescan" THEN asked \cup (files \ done) ELSE asked
             /\ UNCHANGED <<disk, shown, work, edit, owed, rescans>>
(* analyze_these; spawn_analysis_worker returns at once while ANALYZING *)
RescanAsksForAnalysis ==
             /\ busy = "scanned" /\ busy' = "replying"
             /\ LET found == reply.files \ reply.done IN
                IF worker \/ found = {} THEN UNCHANGED work
                ELSE worker' = TRUE /\ todo' = found /\ wlabel' = label /\ UNCHANGED finished
             /\ UNCHANGED <<disk, shown, reply, asked, edit, owed, rescans>>
ReplyLands == /\ busy = "replying" /\ busy' = "no" /\ reply' = Nothing
              /\ list' = reply.files /\ shownDone' = reply.done /\ shownLabel' = reply.label
              /\ UNCHANGED <<disk, work, asked, edit, owed, rescans>>
TrackAnalyzed == /\ worker /\ \E t \in todo :
                      /\ todo' = todo \ {t} /\ done' = done \cup {t}
                      /\ shownDone' = shownDone \cup ({t} \cap list)
                      /\ shownLabel' = IF t = "old" THEN (IF FreshLabels THEN label ELSE wlabel)
                                       ELSE shownLabel
                 /\ UNCHANGED <<files, label, list, busy, reply, worker, wlabel, finished, asked, edit, owed, rescans>>
WorkerEnds == /\ worker /\ todo = {} /\ worker' = FALSE /\ finished' = TRUE
              /\ UNCHANGED <<disk, shown, busy, reply, todo, wlabel, asked, edit, owed, rescans>>
(* a quiet reload that never asks for analysis, and is skipped while busy *)
ScreenHearsEnd == /\ finished /\ finished' = FALSE
                  /\ busy' = IF busy = "no" THEN "reload" ELSE busy
                  /\ UNCHANGED <<disk, shown, reply, worker, todo, wlabel, asked, edit, owed, rescans>>
YouLabel == /\ Edits /\ edit = "none" /\ edit' = "saving" /\ shownLabel' = TRUE
            /\ UNCHANGED <<disk, list, shownDone, busy, reply, work, asked, owed, rescans>>
LabelSaved == /\ edit = "saving" /\ edit' = "saved" /\ label' = TRUE
              /\ UNCHANGED <<files, done, shown, busy, reply, work, asked, owed, rescans>>
AnswerLands == /\ edit = "saved" /\ edit' = "over" /\ shownLabel' = TRUE
               /\ UNCHANGED <<disk, list, shownDone, busy, reply, work, asked, owed, rescans>>

Next == SongArrives \/ RescanStarts \/ ScanReads \/ RescanAsksForAnalysis \/ ReplyLands
        \/ TrackAnalyzed \/ WorkerEnds \/ ScreenHearsEnd \/ YouLabel \/ LabelSaved \/ AnswerLands
Spec == Init /\ [][Next]_vars
AtRest == busy = "no" /\ ~worker /\ ~finished /\ ~owed /\ edit \in {"none", "over"}
\* Once your label is saved, the row keeps showing it.
YourLabelStays == edit = "over" => shownLabel = label
\* Every track a rescan found gets analyzed before everything settles.
FoundTracksAreAnalyzed == AtRest => asked \subseteq done
\* An analyzed track is shown as analyzed when everything has settled.
AnalysisIsShown == AtRest => (done \cap list) \subseteq shownDone
=============================================================================

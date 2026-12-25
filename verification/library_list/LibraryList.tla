----------------------------- MODULE LibraryList -----------------------------
(* The library list on screen: rescans, background analysis and your edits (#270).
   state.svelte.ts  doRefreshLibrary, #reloadLibraryQuiet, #beginLibraryScan, #applyLibraryScan, doSetLabel,
                    #flushAnalysisProgress, the analysis-progress / analysis-done listeners
   library-sort.ts  keepShownLabel, applyAnalysisProgressBatch
   lib.rs           refresh_library, spawn_analysis_workers, run_analysis_worker, AnalysisQueue, set_label
   "old" is listed and not yet analyzed; "new" may be added while the worker
   runs. The label is on "old". Left out: failed scans, saves and analyses,
   folder labels, bars, tags, arrivals, several workers. *)
CONSTANTS Edits, Adds
Tracks == {"old", "new"}
VARIABLES files, done, label,           \* on disk
          list, shownDone, shownLabel,  \* on screen
          busy, reply, reloadOwed,      \* #libraryBusy, the scan under way, #libraryReloadOwed
          kept,                         \* "old" is in #labelEdits
          worker, todo,                 \* AnalysisQueue: workers > 0, waiting and in_flight
          unread, finished,             \* #pendingAnalysis, unread analysis-done
          asked,                        \* ghost: tracks a rescan found unanalyzed
          edit, owed, rescans
disk == <<files, done, label>>
shown == <<list, shownDone, shownLabel>>
scan == <<busy, reply, reloadOwed, kept>>
work == <<worker, todo, unread, finished>>
vars == <<disk, shown, scan, work, asked, edit, owed, rescans>>
Nothing == [files |-> {}, done |-> {}, label |-> FALSE]
Init == /\ files = {"old"} /\ done = {} /\ label = FALSE
        /\ list = {"old"} /\ shownDone = {} /\ shownLabel = FALSE
        /\ busy = "no" /\ reply = Nothing /\ reloadOwed = FALSE /\ kept = FALSE
        /\ worker = FALSE /\ todo = {} /\ unread = {} /\ finished = FALSE
        /\ asked = {} /\ edit = "none" /\ owed = FALSE /\ rescans = 0

SongArrives == /\ Adds /\ files = {"old"} /\ worker /\ files' = Tracks /\ owed' = TRUE
               /\ UNCHANGED <<done, label, shown, scan, work, asked, edit, rescans>>
(* #beginLibraryScan: a scan that starts now reads every label already saved *)
ScanBegins(kind) == /\ busy = "no" /\ busy' = kind /\ reloadOwed' = FALSE
                    /\ kept' = (kept /\ edit \in {"saving", "saved"}) /\ UNCHANGED reply
RescanStarts == /\ (rescans = 0 \/ owed) /\ rescans' = 1 /\ owed' = FALSE
                /\ ScanBegins("rescan")
                /\ UNCHANGED <<disk, shown, work, asked, edit>>
ScanReads == /\ busy \in {"rescan", "reload"}
             /\ reply' = [files |-> files, done |-> done, label |-> label]
             /\ busy' = IF busy = "rescan" THEN "scanned" ELSE "replying"
             /\ asked' = IF busy = "rescan" THEN asked \cup (files \ done) ELSE asked
             /\ UNCHANGED <<disk, shown, reloadOwed, kept, work, edit, owed, rescans>>
(* AnalysisQueue::add, also while workers run *)
RescanAsksForAnalysis ==
             /\ busy = "scanned" /\ busy' = "replying"
             /\ LET found == reply.files \ reply.done IN
                todo' = todo \cup found /\ worker' = (worker \/ found # {})
             /\ UNCHANGED <<disk, shown, reply, reloadOwed, kept, unread, finished, asked, edit, owed, rescans>>
(* #applyLibraryScan: a kept label is not taken from the reply *)
ReplyLands == /\ busy = "replying" /\ busy' = "no" /\ reply' = Nothing
              /\ list' = reply.files /\ shownDone' = reply.done
              /\ shownLabel' = IF kept THEN shownLabel ELSE reply.label
              /\ UNCHANGED <<disk, reloadOwed, kept, work, asked, edit, owed, rescans>>
TrackAnalyzed == /\ worker /\ \E t \in todo :
                      todo' = todo \ {t} /\ done' = done \cup {t} /\ unread' = unread \cup {t}
                 /\ UNCHANGED <<files, label, shown, scan, worker, finished, asked, edit, owed, rescans>>
(* #flushAnalysisProgress: the row's own label is ignored (keepShownLabel) *)
ProgressLands == /\ unread # {} /\ unread' = {} /\ shownDone' = shownDone \cup (unread \cap list)
                 /\ UNCHANGED <<disk, list, shownLabel, scan, worker, todo, finished, asked, edit, owed, rescans>>
WorkerEnds == /\ worker /\ todo = {} /\ worker' = FALSE /\ finished' = TRUE
              /\ UNCHANGED <<disk, shown, scan, todo, unread, asked, edit, owed, rescans>>
(* flushes, then asks for a quiet reload, which waits while a scan is under way *)
ScreenHearsEnd == /\ finished /\ finished' = FALSE
                  /\ unread' = {} /\ shownDone' = shownDone \cup (unread \cap list)
                  /\ IF busy = "no" THEN ScanBegins("reload")
                     ELSE reloadOwed' = TRUE /\ UNCHANGED <<busy, reply, kept>>
                  /\ UNCHANGED <<disk, list, shownLabel, worker, todo, asked, edit, owed, rescans>>
OwedReloadStarts == /\ reloadOwed /\ ScanBegins("reload")
                    /\ UNCHANGED <<disk, shown, work, asked, edit, owed, rescans>>
YouLabel == /\ Edits /\ edit = "none" /\ edit' = "saving" /\ shownLabel' = TRUE /\ kept' = TRUE
            /\ UNCHANGED <<disk, list, shownDone, busy, reply, reloadOwed, work, asked, owed, rescans>>
LabelSaved == /\ edit = "saving" /\ edit' = "saved" /\ label' = TRUE
              /\ UNCHANGED <<files, done, shown, scan, work, asked, owed, rescans>>
AnswerLands == /\ edit = "saved" /\ edit' = "over" /\ shownLabel' = TRUE
               /\ UNCHANGED <<disk, list, shownDone, scan, work, asked, owed, rescans>>

Next == SongArrives \/ RescanStarts \/ ScanReads \/ RescanAsksForAnalysis \/ ReplyLands
        \/ TrackAnalyzed \/ ProgressLands \/ WorkerEnds \/ ScreenHearsEnd \/ OwedReloadStarts
        \/ YouLabel \/ LabelSaved \/ AnswerLands
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)
AtRest == busy = "no" /\ ~reloadOwed /\ ~worker /\ ~finished /\ ~owed /\ edit \in {"none", "over"}
\* Once your label is saved, the row keeps showing it.
YourLabelStays == edit = "over" => shownLabel = label
\* Every track a rescan found gets analyzed before everything settles.
FoundTracksAreAnalyzed == AtRest => asked \subseteq done
\* An analyzed track is shown as analyzed when everything has settled.
AnalysisIsShown == AtRest => (done \cap list) \subseteq shownDone
\* Nothing keeps rescanning or analyzing: the rules about rest are always reached.
EverythingSettles == <>[]AtRest
=============================================================================

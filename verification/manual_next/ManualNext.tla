------------------------------ MODULE ManualNext ------------------------------
(* A press of Next (#164): the screen button, the notification and the
   verification control all call request_skip_next in src-tauri/src/lib.rs.
   press_manual_next and the funkot-next-wait thread send the request with
   dispatch_manual_next; the audio callback's publish_next_state resolves it;
   commit_future_update_on (a saved list or queue change, including a manual
   track taking the next slot) reports a discard through
   forget_discarded_manual_next; the workers of spawn_analysis_workers yield
   to it through LIBRARY_ANALYSIS_BUSY, the number of files they hold.

   Each host action is one atomic load or store, or one section under the
   render mutex. Each trailing comment "lib.rs:FN | FRAGMENT" binds the action
   to text that must appear in function FN; check_manual_next.py rejects the
   model when the fragment is missing.

   The engine (funkot-core, pinned by funkot-core.commit) is abstract. One
   render may drain the navigation channel and then take one step: prepare
   the next track, start a transition into it, end that transition (the next
   track becomes current) or finish. Normal mode keeps only the last queued
   command (drain_nav_commands with prefetch_depth 0). begin_nav drops
   TransitionToNext when no next track is ready or one is already accepted.
   While the future fence is held, commands stay queued and no transition
   starts.

   The user can pause and resume at any time. Once the fade is silent the
   callback renders nothing. dispatch_manual_next then moves the engine to the
   next track itself with switch_while_paused (#171), and the screen's polling
   takes in a loaded track with refresh_next_while_paused.

   Left out: audition (request_skip_next refuses it, and a paused switch
   leaves it alone), labeling mode, a full navigation channel, reopening the output stream, the startup wait in
   wait_out_startup, and the memory ordering of the atomics: TLC explores
   interleavings of sequentially consistent steps only.

   Break selects a deliberately broken copy of the code, for the runner's
   sensitivity check; "none" is the code. *)

EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxPresses, Tracks, MaxSaves, Slots, Workers, Break

ASSUME Break \in {"none", "no_forget", "unlocked", "no_waiter",
                  "no_current_check", "no_busy_check", "one_flag",
                  "no_switch_refresh", "no_switch_publish"}

VARIABLES
    \* engine (inside the render mutex)
    cur, fin, nxt, xfade, chan, req, fence,
    \* host atomics
    prepared, pending, inflight, expected, busy, obsCur, obsFin,
    \* the user's pause, and whether the last callback ended silent
    paused, silent,
    \* render mutex owner
    lock,
    \* audio callback
    cb, cbDone,
    \* save commit
    fz, saves,
    \* press handlers and wait threads, one slot each
    hpc, hexp, rlock, presses,
    \* library analysis workers
    apc,
    \* history for the rules
    stale, sentDuringDecode

vars == <<cur, fin, nxt, xfade, chan, req, fence, prepared, pending, inflight,
          expected, busy, obsCur, obsFin, lock, cb, cbDone, fz, saves,
          hpc, hexp, rlock, presses, apc, stale, sentDuringDecode,
          paused, silent>>

engineVars == <<cur, fin, nxt, xfade, chan, req, fence>>
hostVars == <<prepared, pending, inflight, expected, busy, obsCur, obsFin>>
slotVars == <<hpc, hexp, rlock, presses>>
historyVars == <<stale, sentDuringDecode>>
pauseVars == <<paused, silent>>

S == 1..Slots
W == 1..Workers
WorkerPcs == {"set", "lp", "li", "back", "dec", "rel", "done"}
Index == 0..(Tracks - 1)
\* A queued command is the track it was sent for; a jump adds Tracks.
Commands == 0..(2 * Tracks - 1)
SlotPcs == {"idle", "lp", "li", "rd", "se", "sp", "rp", "rb",
            "rs", "w1", "wp", "wb", "ws", "wx",
            "d1", "d2", "db", "d3", "d4", "d5", "d5c", "d6", "d7", "d8",
            "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9",
            "t2", "t3", "t4", "t5"}

TypeOK ==
    /\ cur \in Index /\ fin \in BOOLEAN /\ nxt \in BOOLEAN /\ xfade \in BOOLEAN
    /\ chan \in Seq(Commands) /\ Len(chan) <= MaxPresses
    /\ req \in BOOLEAN /\ fence \in BOOLEAN
    /\ prepared \in BOOLEAN /\ pending \in BOOLEAN /\ inflight \in BOOLEAN
    /\ expected \in Index
    /\ busy \in 0..Workers /\ obsCur \in Index /\ obsFin \in BOOLEAN
    /\ lock \in {"none", "cb", "poll", "fz", "dispatch"}
    /\ cb \in {"idle", "c1", "c2", "c3", "c4", "c5"} /\ cbDone \in BOOLEAN
    /\ fz \in {"idle", "held", "f1", "f2", "f3"}
    /\ saves \in 0..MaxSaves
    /\ hpc \in [S -> SlotPcs] /\ hexp \in [S -> Index]
    /\ rlock \in {0} \cup S /\ presses \in 0..MaxPresses
    /\ apc \in [W -> WorkerPcs]
    /\ stale \in BOOLEAN /\ sentDuringDecode \in BOOLEAN
    /\ paused \in BOOLEAN /\ silent \in BOOLEAN

Init ==
    /\ cur = 0 /\ fin = FALSE /\ nxt = FALSE /\ xfade = FALSE
    /\ chan = <<>> /\ req = FALSE /\ fence = FALSE
    /\ prepared = FALSE /\ pending = FALSE /\ inflight = FALSE
    /\ expected = 0 /\ busy = 0
    /\ obsCur = 0 /\ obsFin = FALSE
    /\ lock = "none" /\ cb = "idle" /\ cbDone = FALSE
    /\ fz = "idle" /\ saves = 0
    /\ hpc = [s \in S |-> "idle"] /\ hexp = [s \in S |-> 0]
    /\ rlock = 0 /\ presses = 0
    /\ apc = [w \in W |-> "set"]
    /\ stale = FALSE /\ sentDuringDecode = FALSE
    /\ paused = FALSE /\ silent = FALSE

Go(s, pc) == hpc' = [hpc EXCEPT ![s] = pc]

----------------------------------------------------------------------------
\* press_manual_next: the request lock covers the flag check and the stores

PressLocks(s) ==
    /\ hpc[s] = "idle" /\ rlock = 0 /\ presses < MaxPresses
    /\ rlock' = s /\ presses' = presses + 1 \* control_core.rs:press_manual_next | let _request = self.manual_next_request_lock.lock()
    /\ Go(s, "lp")
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, apc, historyVars, pauseVars>>

\* An earlier Next still owns the button: Ignored.
PressLoadsPending(s) ==
    /\ hpc[s] = "lp"
    /\ IF pending                      \* control_core.rs:press_manual_next | self.manual_next_pending.load(Ordering::Acquire),
       THEN Go(s, "idle") /\ rlock' = 0 \* control_core.rs:press_manual_next | return Ok(ManualNextPress::Ignored);
       ELSE Go(s, "li") /\ UNCHANGED rlock
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, presses, apc, historyVars, pauseVars>>

PressLoadsInFlight(s) ==
    /\ hpc[s] = "li"
    /\ IF inflight                     \* control_core.rs:press_manual_next | self.manual_next_in_flight.load(Ordering::Acquire)) {
       THEN Go(s, "idle") /\ rlock' = 0
       ELSE Go(s, "rd") /\ UNCHANGED rlock
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, presses, apc, historyVars, pauseVars>>

PressReadsCurrent(s) ==
    /\ hpc[s] = "rd"
    /\ hexp' = [hexp EXCEPT ![s] = obsCur] \* control_core.rs:press_manual_next | let current = playback.current()
    /\ Go(s, "se")
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   rlock, presses, apc, historyVars, pauseVars>>

PressStoresExpected(s) ==
    /\ hpc[s] = "se"
    /\ expected' = hexp[s]             \* control_core.rs:press_manual_next | self.manual_next_expected_index.store(current, Ordering::Release);
    /\ Go(s, "sp")
    /\ UNCHANGED <<cur, fin, nxt, xfade, chan, req, fence, prepared, pending,
                   inflight, busy, obsCur, obsFin, lock, cb, cbDone,
                   fz, saves, hexp, rlock, presses, apc, historyVars, pauseVars>>

PressStoresPending(s) ==
    /\ hpc[s] = "sp"
    /\ pending' = TRUE                 \* control_core.rs:press_manual_next | self.manual_next_pending.store(true, Ordering::Release);
    /\ rlock' = 0                      \* control_core.rs:press_manual_next | drop(_request);
    /\ Go(s, "rp")
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   presses, apc, historyVars, pauseVars>>

\* next_dispatch_ready, from the press or from the wait thread. Not ready and
\* not paused: the press returns Waiting and request_skip_next spawns the wait thread,
\* which this slot then runs.
\* A press that returns Waiting, also after a dispatch that returned Ok(false),
\* spawns the wait thread; Ignored and Sent spawn nothing.
WaitOrEnd == IF Break = "no_waiter" THEN "idle" ELSE "w1"
                                       \* lib.rs:request_skip_next | if control().request_skip_next(playback)? != ManualNextPress::Waiting {
                                       \* control_core.rs:press_manual_next | Ok(ManualNextPress::Waiting)

ReadyLoadsPrepared(s) ==
    /\ hpc[s] \in {"rp", "wp"}
    /\ Go(s, IF prepared THEN (IF hpc[s] = "rp" THEN "rb" ELSE "wb")
             ELSE (IF hpc[s] = "rp" THEN "rs" ELSE "ws"))
                                       \* control_core.rs:next_dispatch_ready | self.next_prepared.load(Ordering::Acquire)
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

ReadyLoadsBusy(s) ==
    /\ hpc[s] \in {"rb", "wb"}
    /\ Go(s, IF busy > 0
             THEN (IF hpc[s] = "rb" THEN "rs" ELSE "ws")
             ELSE "d1")                \* control_core.rs:next_dispatch_ready | && self.library_analysis_busy.load(Ordering::SeqCst) == 0
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

\* A paused switch needs neither the callback's report nor a free CPU.
ReadyLoadsPaused(s) ==
    /\ hpc[s] \in {"rs", "ws"}
    /\ Go(s, IF paused THEN "d1"       \* control_core.rs:press_manual_next | let try_now = self.next_dispatch_ready() || playback.paused();
             ELSE IF hpc[s] = "rs" THEN WaitOrEnd ELSE "w1")
                                       \* lib.rs:request_skip_next | if control().next_dispatch_ready() || is_paused() {
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

----------------------------------------------------------------------------
\* the funkot-next-wait thread (request_skip_next), polling every 20 ms

WaitLoadsPending(s) ==
    /\ hpc[s] = "w1"
    /\ \E pc \in IF pending THEN {"wp", "wx"} ELSE {"idle"} : Go(s, pc) \* lib.rs:request_skip_next | while control().manual_next_pending.load(Ordering::Acquire) {
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

\* Playback stopped, failed or lost its device: the thread gives up. The phase
\* is not modeled, so this can happen at any time. It takes the render mutex:
\* the flag may belong to a later press whose dispatch has already checked it.
WaitAbandons(s) ==
    /\ hpc[s] = "wx"
    /\ lock = "none"                   \* lib.rs:request_skip_next | .map(|p| p.render.lock().unwrap_or_else(|e| e.into_inner()));
    /\ pending' = FALSE                \* lib.rs:request_skip_next | Phase::Idle | Phase::Failed | Phase::Disconnected
    /\ Go(s, "idle")
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

----------------------------------------------------------------------------
\* dispatch_manual_next, under the render mutex from the flag check to the
\* return. Ok(true) ends the press or the wait thread; Ok(false) goes (back)
\* to the wait loop. Break "unlocked" is the code before #166: the same steps
\* without the mutex.

Locks == IF Break = "unlocked" THEN UNCHANGED lock ELSE lock = "none" /\ lock' = "dispatch"
Unlocks == IF Break = "unlocked" THEN UNCHANGED lock ELSE lock' = "none"

DispatchLocks(s) ==
    /\ hpc[s] = "d1"
    /\ Locks                           \* control_core.rs:dispatch_manual_next | let mut render = playback.render().lock()
    /\ Go(s, "d2")
    /\ UNCHANGED <<engineVars, hostVars, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

DispatchLoadsPending(s) ==
    /\ hpc[s] = "d2"
    /\ IF pending                      \* control_core.rs:dispatch_manual_next | if !self.manual_next_pending.load(Ordering::Acquire) { return Ok(false); }
       THEN Go(s, "s0") /\ UNCHANGED lock
       ELSE Go(s, "w1") /\ Unlocks
    /\ UNCHANGED <<engineVars, hostVars, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

DispatchLoadsPaused(s) ==
    /\ hpc[s] = "s0"
    /\ Go(s, IF paused THEN "s1" ELSE "db") \* control_core.rs:dispatch_manual_next | if playback.paused_by_user(&render) {
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

\* The readiness check before the call may have run for an earlier press.
DispatchLoadsBusy(s) ==
    /\ hpc[s] = "db"
    /\ IF busy > 0 /\ Break /= "no_busy_check" \* control_core.rs:dispatch_manual_next | if self.library_analysis_busy.load(Ordering::SeqCst) != 0 { return Ok(false); }
       THEN Go(s, "w1") /\ Unlocks
       ELSE Go(s, "d3") /\ UNCHANGED lock
    /\ UNCHANGED <<engineVars, hostVars, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

DispatchReadsNext(s) ==
    /\ hpc[s] = "d3"
    /\ IF nxt                          \* control_core.rs:dispatch_manual_next | if !render.next_ready() { return Ok(false); }
       THEN Go(s, "d4") /\ UNCHANGED lock
       ELSE Go(s, "w1") /\ Unlocks
    /\ UNCHANGED <<engineVars, hostVars, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

DispatchLoadsExpected(s) ==
    /\ hpc[s] = "d4"
    /\ hexp' = [hexp EXCEPT ![s] = expected] \* control_core.rs:dispatch_manual_next | let expected = self.manual_next_expected_index.load(Ordering::Acquire);
    /\ Go(s, "d5")
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   rlock, presses, apc, historyVars, pauseVars>>

\* The track has already moved on: drop this request.
DispatchChecksCurrent(s) ==
    /\ hpc[s] = "d5"
    /\ Go(s, IF (cur /= hexp[s] \/ fin) /\ Break /= "no_current_check"
             THEN "d5c" ELSE "d6")     \* control_core.rs:dispatch_manual_next | if render.current_index() != Some(expected) || render.finished() {
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

DispatchDropsStale(s) ==
    /\ hpc[s] = "d5c"
    /\ pending' = FALSE                \* control_core.rs:dispatch_manual_next | self.manual_next_pending.store(false, Ordering::Release);
    /\ Unlocks
    /\ Go(s, "w1")
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

DispatchSetsInFlight(s) ==
    /\ hpc[s] = "d6"
    /\ inflight' = TRUE                \* control_core.rs:dispatch_manual_next | self.manual_next_in_flight.store(true, Ordering::SeqCst);
    /\ Go(s, "d7")
    /\ UNCHANGED <<engineVars, prepared, pending, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

\* The message carries no index; hexp remembers which track it was for.
DispatchSends(s) ==
    /\ hpc[s] = "d7"
    /\ chan' = Append(chan, hexp[s])   \* control_core.rs:dispatch_manual_next | match playback.send_next() {
    /\ sentDuringDecode' = (sentDuringDecode \/ \E w \in W : apc[w] = "dec")
    /\ Go(s, "d8")
    /\ UNCHANGED <<cur, fin, nxt, xfade, req, fence, hostVars, lock, cb, cbDone,
                   fz, saves, hexp, rlock, presses, apc, stale, pauseVars>>

\* The guard drops when the function returns.
DispatchClearsPending(s) ==
    /\ hpc[s] = "d8"
    /\ pending' = FALSE                \* control_core.rs:dispatch_manual_next | self.manual_next_pending.store(false, Ordering::Release);
    /\ Unlocks
    /\ Go(s, "idle")
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

----------------------------------------------------------------------------
\* switch_while_paused, called by dispatch_manual_next with the mutex held.
\* publish_paused_engine runs before the switch (s2 to s6) and after it (s9 to
\* t5). cbDone holds the comparison of whichever thread owns the mutex.

\* poll_events takes in a next track the loader has finished.
LoaderDelivers == ~nxt /\ ~xfade /\ ~fin /\ ~fence /\ cur + 1 < Tracks
Polls == nxt' \in (IF LoaderDelivers THEN {FALSE, TRUE} ELSE {nxt})

\* The callback is still fading out: wait.
SwitchLoadsSilent(s) ==
    /\ hpc[s] = "s1"
    /\ IF silent                       \* control_core.rs:switch_while_paused | if self.fade.silent().is_none() { return false; }
       THEN Go(s, IF Break = "no_switch_refresh" THEN "s6" ELSE "s2") /\ UNCHANGED lock
       ELSE Go(s, "w1") /\ Unlocks
    /\ UNCHANGED <<engineVars, hostVars, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

SwitchStoresPrepared(s) ==
    /\ hpc[s] \in {"s2", "s9"}
    /\ Polls                           \* lib.rs:publish_paused_engine | for event in render.engine.poll_events() {
    /\ prepared' = nxt'                \* lib.rs:publish_paused_engine | publish_next_state(&render.engine);
    /\ Go(s, IF hpc[s] = "s2" THEN "s3" ELSE "t2")
    /\ UNCHANGED <<cur, fin, xfade, chan, req, fence, pending, inflight,
                   expected, busy, obsCur, obsFin, lock, cb, cbDone, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

SwitchChecksCompleted(s) ==
    /\ hpc[s] \in {"s3", "t2"}
    /\ cbDone' = (fin \/ cur /= expected)
    /\ Go(s, IF hpc[s] = "s3" THEN "s4" ELSE "t3")
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, fz, saves,
                   hexp, rlock, presses, apc, historyVars, pauseVars>>

SwitchClearsPending(s) ==
    /\ hpc[s] \in {"s4", "t3"}
    /\ pending' = IF cbDone THEN FALSE ELSE pending
    /\ Go(s, IF hpc[s] = "s4" THEN "s5" ELSE "t4")
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

SwitchClearsInFlight(s) ==
    /\ hpc[s] \in {"s5", "t4"}
    /\ inflight' = IF cbDone THEN FALSE ELSE inflight
    /\ Go(s, IF hpc[s] = "s5" THEN "s6" ELSE "t5")
    /\ UNCHANGED <<engineVars, prepared, pending, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

\* The first publish ends in the check: the track moved on, or no next track
\* is ready yet.
SwitchChecksPending(s) ==
    /\ hpc[s] = "s6"
    /\ obsCur' = cur /\ obsFin' = fin  \* lib.rs:publish_paused_engine | self.publish_engine_observation(&render.engine);
    /\ IF pending /\ nxt               \* control_core.rs:switch_while_paused | if !self.manual_next_pending.load(Ordering::Acquire) || !render.next_ready() { return false; }
       THEN Go(s, "s7") /\ UNCHANGED lock
       ELSE Go(s, "w1") /\ Unlocks
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, busy,
                   cb, cbDone, fz, saves, hexp, rlock, presses, apc,
                   historyVars, pauseVars>>

SwitchSetsInFlight(s) ==
    /\ hpc[s] = "s7"
    /\ inflight' = TRUE                \* control_core.rs:switch_while_paused | self.manual_next_in_flight.store(true, Ordering::SeqCst);
    /\ Go(s, "s8")
    /\ UNCHANGED <<engineVars, prepared, pending, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, hexp,
                   rlock, presses, apc, historyVars, pauseVars>>

\* begin_nav runs a jump at once. While the future fence is held it queues it.
SwitchJumps(s) ==
    /\ hpc[s] = "s8"
    /\ pending' = FALSE                \* control_core.rs:switch_while_paused | self.manual_next_pending.store(false, Ordering::Release);
    /\ stale' = (stale \/ cur /= expected)
    /\ IF fence                        \* control_core.rs:switch_while_paused | render.jump_paused();
       THEN chan' = Append(chan, Tracks + cur) /\ UNCHANGED <<cur, nxt, req>>
       ELSE cur' = cur + 1 /\ nxt' = FALSE /\ req' = FALSE /\ UNCHANGED chan
    /\ IF Break = "no_switch_publish"
       THEN Go(s, "idle") /\ Unlocks
       ELSE Go(s, "s9") /\ UNCHANGED lock
    /\ UNCHANGED <<fin, xfade, fence, prepared, inflight, expected, busy,
                   obsCur, obsFin, cb, cbDone, fz, saves, hexp, rlock,
                   presses, apc, sentDuringDecode, pauseVars>>

SwitchPublishes(s) ==
    /\ hpc[s] = "t5"
    /\ obsCur' = cur /\ obsFin' = fin
    /\ Unlocks
    /\ Go(s, "idle")                   \* control_core.rs:dispatch_manual_next | return Ok(self.switch_while_paused(playback, &mut render));
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, busy,
                   cb, cbDone, fz, saves, hexp, rlock, presses, apc,
                   historyVars, pauseVars>>

----------------------------------------------------------------------------
\* The user pauses or resumes.

UserTogglesPause ==
    /\ paused' = ~paused
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   slotVars, apc, historyVars, silent>>

\* The screen polls while paused. It publishes with the callback's steps.
PollRefreshes ==
    /\ cb = "idle" /\ lock = "none"
    /\ paused /\ silent                \* lib.rs:refresh_next_while_paused | if playback.paused_by_user(&render) && control().fade.silent().is_some() {
    /\ lock' = "poll" /\ cb' = "c1"
    /\ Polls                           \* lib.rs:refresh_next_while_paused | playback.publish_paused_engine(&mut render);
    /\ UNCHANGED <<cur, fin, xfade, chan, req, fence, hostVars, cbDone, fz,
                   saves, slotVars, apc, historyVars, pauseVars>>

----------------------------------------------------------------------------
\* The audio callback in RenderStep::pull, under the render mutex
\* (try_lock: a miss renders nothing and changes nothing here).

\* Engine::render: drain_nav_commands, then one step of the engine.
Drain ==
    IF fence \/ chan = <<>> THEN [c |-> chan, r |-> req, s |-> FALSE, j |-> FALSE]
    ELSE LET last == chan[Len(chan)] IN
         IF nxt /\ last >= Tracks
         THEN [c |-> <<>>, r |-> FALSE, s |-> last /= Tracks + cur, j |-> TRUE]
         ELSE IF nxt /\ ~req
         THEN [c |-> <<>>, r |-> TRUE, s |-> last /= cur, j |-> FALSE]
         ELSE [c |-> <<>>, r |-> req, s |-> FALSE, j |-> FALSE]

CallbackRenders ==
    /\ cb = "idle" /\ lock = "none"
    /\ ~(paused /\ silent)            \* render_step.rs:pull | let already_silent = requested_pause && self.fade.is_silent();
    /\ lock' = "cb" /\ cb' = "c1"
    /\ LET d == Drain IN
       /\ chan' = d.c
       /\ stale' = (stale \/ d.s)
       /\ \/ \* a queued jump switches at once
             /\ d.j
             /\ cur' = cur + 1 /\ nxt' = FALSE /\ req' = FALSE /\ UNCHANGED <<xfade, fin>>
          \/ /\ ~d.j /\ nxt' = nxt /\ xfade' = xfade /\ cur' = cur /\ fin' = fin /\ req' = d.r
          \* the loader's next track arrives
          \/ /\ LoaderDelivers
             /\ nxt' = TRUE /\ UNCHANGED <<xfade, cur, fin>> /\ req' = d.r
          \* a transition into the next track starts (accepted Next, or the end)
          \/ /\ ~d.j /\ nxt /\ ~xfade /\ ~fence
             /\ nxt' = FALSE /\ xfade' = TRUE /\ UNCHANGED <<cur, fin>> /\ req' = d.r
          \* the transition ends: the next track is current
          \/ /\ xfade
             /\ cur' = cur + 1 /\ xfade' = FALSE /\ req' = FALSE /\ UNCHANGED <<nxt, fin>>
          \* the last track ends with nothing after it
          \/ /\ ~nxt /\ ~xfade /\ ~fin /\ cur + 1 = Tracks
             /\ fin' = TRUE /\ req' = FALSE /\ UNCHANGED <<nxt, xfade, cur>>
    /\ UNCHANGED <<fence, hostVars, cbDone, fz, saves, slotVars, apc,
                   sentDuringDecode, pauseVars>>
                                       \* render_step.rs:pull | let frames = self.fade.render(out, requested_pause, |out| state.render(out));

CallbackStoresPrepared ==
    /\ cb = "c1"
    /\ prepared' = nxt                 \* control_core.rs:publish_next_state | self.next_prepared.store(next_ready, Ordering::Relaxed);
    /\ cb' = "c2"
    /\ UNCHANGED <<engineVars, pending, inflight, expected, busy, obsCur,
                   obsFin, lock, cbDone, fz, saves, slotVars, apc, historyVars, pauseVars>>

CallbackChecksCompleted ==
    /\ cb = "c2"
    /\ cbDone' = (fin \/ cur /= expected) \* control_core.rs:manual_next_completed | finished || current != Some(expected)
    /\ cb' = "c3"
    /\ UNCHANGED <<engineVars, hostVars, lock, fz, saves, slotVars, apc,
                   historyVars, pauseVars>>

CallbackClearsPending ==
    /\ cb = "c3"
    /\ pending' = IF cbDone THEN FALSE ELSE pending \* control_core.rs:publish_next_state | self.manual_next_pending.store(false, Ordering::Release);
    /\ cb' = "c4"
    /\ UNCHANGED <<engineVars, prepared, inflight, expected, busy, obsCur,
                   obsFin, lock, cbDone, fz, saves, slotVars, apc, historyVars, pauseVars>>

CallbackClearsInFlight ==
    /\ cb = "c4"
    /\ inflight' = IF cbDone THEN FALSE ELSE inflight \* control_core.rs:publish_next_state | self.manual_next_in_flight.store(false, Ordering::Release);
    /\ cb' = "c5"
    /\ UNCHANGED <<engineVars, prepared, pending, expected, busy, obsCur,
                   obsFin, lock, cbDone, fz, saves, slotVars, apc, historyVars, pauseVars>>

CallbackPublishes ==
    /\ cb = "c5"
    /\ obsCur' = cur /\ obsFin' = fin  \* render_step.rs:pull | self.observation.publish(snapshot.current, snapshot.finished);
    /\ silent' \in IF lock = "poll" THEN {silent} ELSE {FALSE, paused}
                                       \* render_step.rs:pull | paused.load(Ordering::Relaxed) && self.fade.is_silent(),
    /\ cb' = "idle" /\ lock' = "none"
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, busy,
                   cbDone, fz, saves, slotVars, apc, historyVars, paused>>

----------------------------------------------------------------------------
\* A saved list or queue change (command_with, reconfigure_admission in
\* playlist_service.rs) and a manual track taking the next slot.

SaveBegins ==
    /\ fz = "idle" /\ lock = "none" /\ saves < MaxSaves
    \* begin_future_update refuses during a transition or a navigation
    /\ ~xfade /\ ~req /\ chan = <<>> /\ ~fin
    /\ fence' = TRUE /\ saves' = saves + 1 /\ fz' = "held"
    /\ UNCHANGED <<cur, fin, nxt, xfade, chan, req, hostVars, lock, cb, cbDone,
                   slotVars, apc, historyVars, pauseVars>>

SaveAborts ==
    /\ fz = "held" /\ lock = "none"
    /\ fence' = FALSE /\ fz' = "idle"
    /\ UNCHANGED <<cur, fin, nxt, xfade, chan, req, hostVars, lock, cb, cbDone,
                   saves, slotVars, apc, historyVars, pauseVars>>

\* commit_future_update drains the channel and the deferred commands, drops
\* the next track and cancels the accepted request.
SaveCommits ==
    /\ fz = "held" /\ lock = "none"
    /\ chan' = <<>> /\ nxt' = FALSE /\ req' = FALSE /\ fence' = FALSE
                                       \* lib.rs:commit_future_update_on | FutureUpdate::commit(&mut *render,token,prepared);
    /\ lock' = "fz" /\ fz' = IF Break = "no_forget" THEN "f3" ELSE "f1"
    /\ UNCHANGED <<cur, fin, xfade, hostVars, cb, cbDone, saves, slotVars,
                   apc, historyVars, pauseVars>>

ForgetClearsPrepared ==
    /\ fz = "f1"
    /\ prepared' = FALSE               \* control_core.rs:forget_discarded_manual_next | self.next_prepared.store(false, Ordering::SeqCst);
    /\ fz' = "f2"
    /\ UNCHANGED <<engineVars, pending, inflight, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, saves, slotVars, apc, historyVars, pauseVars>>

ForgetClearsInFlight ==
    /\ fz = "f2"
    /\ inflight' = FALSE               \* control_core.rs:forget_discarded_manual_next | self.manual_next_in_flight.store(false, Ordering::SeqCst);
    /\ fz' = "f3"
    /\ UNCHANGED <<engineVars, prepared, pending, expected, busy, obsCur,
                   obsFin, lock, cb, cbDone, saves, slotVars, apc, historyVars, pauseVars>>

\* commit_future_update_on publishes the observation.
DiscardReleasesLock ==
    /\ fz = "f3"
    /\ obsCur' = cur /\ obsFin' = fin  \* lib.rs:commit_future_update_on | playback.publish_engine_observation(&render.engine);
    /\ fz' = "idle" /\ lock' = "none"
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, busy,
                   cb, cbDone, saves, slotVars, apc, historyVars, pauseVars>>

----------------------------------------------------------------------------
\* The analysis workers of spawn_analysis_workers, each with one file that
\* still needs decoding: analyze_library_file, through decode_for_analysis.

SetsWorker(w, pc) == apc' = [apc EXCEPT ![w] = pc]

\* Break "one_flag" is a flag shared by all workers instead of a count: the
\* first release clears it for the others.
Released == IF Break = "one_flag" THEN 0 ELSE busy - 1
Claimed == IF Break = "one_flag" THEN 1 ELSE busy + 1

AnalysisClaims(w) ==
    /\ apc[w] = "set"
    /\ busy' = Claimed                 \* lib.rs:claim_analysis | control().library_analysis_busy.fetch_add(1, Ordering::SeqCst);
    /\ SetsWorker(w, "lp")
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, slotVars, historyVars, pauseVars>>

AnalysisLoadsPending(w) ==
    /\ apc[w] = "lp"
    /\ SetsWorker(w, IF pending THEN "back" ELSE "li") \* lib.rs:manual_next_waiting | control().manual_next_pending.load(Ordering::Acquire),
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   slotVars, historyVars, pauseVars>>

AnalysisLoadsInFlight(w) ==
    /\ apc[w] = "li"
    /\ SetsWorker(w, IF inflight THEN "back" ELSE "dec") \* lib.rs:manual_next_waiting | control().manual_next_in_flight.load(Ordering::Acquire))
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   slotVars, historyVars, pauseVars>>

\* Release, wait_out_startup, then try again.
AnalysisYields(w) ==
    /\ apc[w] = "back"
    /\ busy' = Released                \* lib.rs:drop | control().library_analysis_busy.fetch_sub(1, Ordering::SeqCst);
    /\ SetsWorker(w, "set")            \* lib.rs:decode_for_analysis | let Some(claim) = claim_analysis() else { continue; };
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, slotVars, historyVars, pauseVars>>

AnalysisDecodes(w) ==
    /\ apc[w] = "dec"
    /\ SetsWorker(w, "rel")            \* lib.rs:decode_for_analysis | match runtime().media.decode_file_unless(path, &interrupted) {
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   slotVars, historyVars, pauseVars>>

\* A waiting Next or a loader that needs the CPU stops the decode. The loader
\* is not modeled, so this can happen at any time.
AnalysisInterrupted(w) ==
    /\ apc[w] = "dec"
    /\ SetsWorker(w, "back")           \* lib.rs:decode_for_analysis | Ok(None) => drop(claim),
    /\ UNCHANGED <<engineVars, hostVars, lock, cb, cbDone, fz, saves,
                   slotVars, historyVars, pauseVars>>

AnalysisReleases(w) ==
    /\ apc[w] = "rel"
    /\ busy' = Released                \* lib.rs:analyze_library_file | drop(claim);
    /\ SetsWorker(w, "done")
    /\ UNCHANGED <<engineVars, prepared, pending, inflight, expected, obsCur,
                   obsFin, lock, cb, cbDone, fz, saves, slotVars, historyVars, pauseVars>>

----------------------------------------------------------------------------

Next ==
    \/ \E s \in S :
        \/ PressLocks(s) \/ PressLoadsPending(s) \/ PressLoadsInFlight(s)
        \/ PressReadsCurrent(s) \/ PressStoresExpected(s) \/ PressStoresPending(s)
        \/ ReadyLoadsPrepared(s) \/ ReadyLoadsBusy(s) \/ ReadyLoadsPaused(s)
        \/ WaitLoadsPending(s) \/ WaitAbandons(s)
        \/ DispatchLocks(s) \/ DispatchLoadsPending(s) \/ DispatchLoadsBusy(s)
        \/ DispatchReadsNext(s)
        \/ DispatchLoadsExpected(s) \/ DispatchChecksCurrent(s) \/ DispatchDropsStale(s)
        \/ DispatchSetsInFlight(s) \/ DispatchSends(s) \/ DispatchClearsPending(s)
        \/ DispatchLoadsPaused(s) \/ SwitchLoadsSilent(s) \/ SwitchStoresPrepared(s)
        \/ SwitchChecksCompleted(s) \/ SwitchClearsPending(s)
        \/ SwitchClearsInFlight(s) \/ SwitchChecksPending(s)
        \/ SwitchSetsInFlight(s) \/ SwitchJumps(s) \/ SwitchPublishes(s)
    \/ UserTogglesPause \/ PollRefreshes
    \/ CallbackRenders \/ CallbackStoresPrepared \/ CallbackChecksCompleted
    \/ CallbackClearsPending \/ CallbackClearsInFlight \/ CallbackPublishes
    \/ SaveBegins \/ SaveAborts \/ SaveCommits
    \/ ForgetClearsPrepared \/ ForgetClearsInFlight
    \/ DiscardReleasesLock
    \/ \E w \in W :
        \/ AnalysisClaims(w) \/ AnalysisLoadsPending(w) \/ AnalysisLoadsInFlight(w)
        \/ AnalysisYields(w) \/ AnalysisDecodes(w) \/ AnalysisInterrupted(w)
        \/ AnalysisReleases(w)

Spec == Init /\ [][Next]_vars

\* Thread locals that are written before every read are dead elsewhere;
\* TLC counts states that differ only in dead locals as one.
\* The workers are interchangeable: only how many are at each step matters.
LiveExp(s) == IF hpc[s] \in {"se", "d5", "d6", "d7"} THEN hexp[s] ELSE 0
Live == <<cur, fin, nxt, xfade, chan, req, fence, prepared, pending, inflight,
          expected, busy, obsCur, obsFin, lock, cb,
          (cb \in {"c3", "c4"} \/ \E s \in S : hpc[s] \in {"s4", "s5", "t3", "t4"}) /\ cbDone,
          paused, silent, fz, saves, hpc,
          [s \in S |-> LiveExp(s)], rlock, presses,
          [pc \in WorkerPcs |-> Cardinality({w \in W : apc[w] = pc})],
          stale, sentDuringDecode>>

----------------------------------------------------------------------------
\* Rules

\* The track is about to change or has ended: the next callback that runs
\* publish_next_state clears both flags. PausedSwitchFreesButton covers the
\* pause, when no callback does.
Resolved == fin \/ cur /= expected \/ xfade

\* A press past both flag checks, or its wait thread: it will store PENDING,
\* send, or give up only when PENDING is already false.
Owner == \E s \in S : hpc[s] \notin {"idle", "lp", "li"}

\* A discard in progress that will clear IN_FLIGHT.
Forgetting == fz \in {"f1", "f2"}

\* A sent Next is on its way to the engine, accepted by it, or resolved, or a
\* press that owns the button will send again.
\* Broken: Next does nothing until the track ends by itself (#154).
SentNextNotStuck ==
    inflight => (chan /= <<>> \/ req \/ Resolved \/ Forgetting \/ Owner)

\* An accepted press still has a thread that will send it, or is resolved.
\* Broken: the press is silently lost and every later press is Ignored.
PressNotLost == pending => (Owner \/ Resolved)

\* The engine accepts a Next only while the track it was pressed on is
\* current. Broken: one press skips a track the listener never skipped.
OneTrackPerPress == ~stale

\* While paused, a track change leaves the button free for the next press.
\* Broken: after one switch, Next does nothing until playback resumes.
PausedSwitchFreesButton ==
    (paused /\ silent /\ lock = "none") => ~(inflight /\ (cur /= expected \/ fin))

\* No Next that needs a transition plan is sent while any worker decodes a
\* file. A paused switch needs no plan.
\* Broken: the manual transition plan and the decode compete for the CPU.
NoSendDuringDecode == ~sentDuringDecode

=============================================================================

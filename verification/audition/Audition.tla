---------------------------- MODULE Audition ----------------------------
(* Transition audition (#115): two audition_transition requests, the
   〔再開〕 banner (resume_autodj) and the in-app pause button (toggle_pause),
   all in src-tauri/src/lib.rs. Each action is one store or one locked
   section in the code; the comment on each conjunct names its line.
   The main engine already exists. A cold start reaches the same state as a
   queue that the listener has not asked to play (start_impl initial_paused).
   Display parking in AuditionSession, stale audition events, Android notification
   transport, skip and output-device loss are outside this model.
   Serialize = FALSE removes AUDITION_LOCK and restores the pre-#115 guards.
   RestoreOnFailure = FALSE restores the pre-#115 blanket unmute on failure. *)

CONSTANTS Serialize, RestoreOnFailure

Req == {1, 2}

VARIABLES
    paused,      \* Playback::paused, the one flag the audio callback reads
    auditioning, \* AUDITIONING
    preparing,   \* AUDITION_PREPARING
    installed,   \* RenderState::audition: 0 = none, r = engine built by request r
    wantMain,    \* ghost: the listener's own choice that the queue plays
    before,      \* prepare_audition's `before` for each request
    pc,          \* progress of each audition_transition call
    rpc,         \* progress of the resume_autodj call
    tpc          \* progress of the toggle_pause call

vars == <<paused, auditioning, preparing, installed, wantMain, before, pc, rpc, tpc>>

Running == {"muted", "building", "built", "flagged", "swapped", "unmuted"}

TypeOK ==
    /\ paused \in BOOLEAN /\ auditioning \in BOOLEAN /\ preparing \in BOOLEAN
    /\ installed \in {0} \cup Req /\ wantMain \in BOOLEAN
    /\ before \in [Req -> BOOLEAN]
    /\ pc \in [Req -> {"idle", "done", "failed"} \cup Running]
    /\ rpc \in {"idle", "checked", "muted", "restored", "taken"}
    /\ tpc \in {"idle", "checked"}

Init ==
    /\ paused \in BOOLEAN
    /\ wantMain = ~paused
    /\ auditioning = FALSE /\ preparing = FALSE /\ installed = 0
    /\ before = [r \in Req |-> FALSE]
    /\ pc = [r \in Req |-> "idle"]
    /\ rpc = "idle" /\ tpc = "idle"

\* During decode, audition_preparing excludes other transport commands while
\* the lock is released for OS facts. AudioFocusPort covers interruptions.
CommandBusy == (\E r \in Req : pc[r] \in Running) \/ rpc # "idle" \/ tpc # "idle"

MainAudible == installed = 0 /\ ~paused
BannerShown == auditioning \/ preparing
Building == \E r \in Req : pc[r] \in {"muted", "building", "built"}

Listen(r) ==
    /\ pc[r] \in {"idle", "done", "failed"}
    /\ Serialize => ~CommandBusy           \* lib.rs:audition_transition | let transport = self.core.try_audition_lock()?;
    /\ preparing' = TRUE                \* control_core.rs:prepare_audition | self.audition_preparing.store(true, Ordering::Release);
    /\ before' = [before EXCEPT ![r] = paused]  \* control_core.rs:prepare_audition | let before = paused.swap(true, Ordering::AcqRel);
    /\ paused' = TRUE                   \* control_core.rs:prepare_audition | let before = paused.swap(true, Ordering::AcqRel);
    /\ pc' = [pc EXCEPT ![r] = "muted"]
    /\ UNCHANGED <<auditioning, installed, wantMain, rpc, tpc>>

BeginDecode(r) ==
    /\ pc[r] = "muted"                  \* control_core.rs:prepare_audition | drop(transport);
    /\ pc' = [pc EXCEPT ![r] = "building"]
    /\ UNCHANGED <<paused, auditioning, preparing, installed, wantMain, before, rpc, tpc>>

EndDecode(r) ==
    /\ pc[r] = "building"               \* control_core.rs:prepare_audition | self.audition_lock.lock()
    /\ pc' = [pc EXCEPT ![r] = "built"]
    /\ UNCHANGED <<paused, auditioning, preparing, installed, wantMain, before, rpc, tpc>>

PrepareFails(r) ==
    /\ pc[r] = "built"
    /\ paused' = IF RestoreOnFailure THEN before[r] ELSE FALSE  \* control_core.rs:prepare_audition | paused.store(before, Ordering::Relaxed);
    /\ preparing' = FALSE               \* control_core.rs:prepare_audition | self.audition_preparing.store(false, Ordering::Release);
    /\ pc' = [pc EXCEPT ![r] = "failed"]
    /\ UNCHANGED <<auditioning, installed, wantMain, before, rpc, tpc>>

RaiseAuditioning(r) ==
    /\ pc[r] = "built"
    /\ auditioning' = TRUE              \* control_core.rs:park_audition | self.set_auditioning(true);
    /\ pc' = [pc EXCEPT ![r] = "flagged"]
    /\ UNCHANGED <<paused, preparing, installed, wantMain, before, rpc, tpc>>

SwapInAudition(r) ==
    /\ pc[r] = "flagged"
    /\ installed' = r                   \* lib.rs:install_audition | state.audition = Some(engine);
    /\ pc' = [pc EXCEPT ![r] = "swapped"]
    /\ UNCHANGED <<paused, auditioning, preparing, wantMain, before, rpc, tpc>>

UnmuteAudition(r) ==
    /\ pc[r] = "swapped"
    /\ paused' = FALSE                  \* lib.rs:install_audition | playback.paused.store(false, Ordering::Relaxed);
    /\ pc' = [pc EXCEPT ![r] = "unmuted"]
    /\ UNCHANGED <<auditioning, preparing, installed, wantMain, before, rpc, tpc>>

EndPreparing(r) ==
    /\ pc[r] = "unmuted"
    /\ preparing' = FALSE               \* control_core.rs:prepare_audition | self.audition_preparing.store(false, Ordering::Release);
    /\ pc' = [pc EXCEPT ![r] = "done"]
    /\ UNCHANGED <<paused, auditioning, installed, wantMain, before, rpc, tpc>>

PressResume ==
    /\ rpc = "idle"
    /\ BannerShown                      \* PlaybackBar.svelte | {#if auditioning}
    /\ IF Serialize THEN ~CommandBusy      \* lib.rs:resume_autodj | let _audition = self.core.try_audition_lock()?;
                    ELSE ~preparing     \* the pre-#115 AUDITION_PREPARING guard
    /\ rpc' = "checked"
    /\ UNCHANGED <<paused, auditioning, preparing, installed, wantMain, before, pc, tpc>>

ResumeMutes ==
    /\ rpc = "checked"
    /\ paused' = TRUE                   \* control_core.rs:resume_autodj | paused.store(true, Ordering::Relaxed);
    /\ rpc' = "muted"
    /\ UNCHANGED <<auditioning, preparing, installed, wantMain, before, pc, tpc>>

ResumeClearsAuditioning ==
    /\ rpc = "muted"
    /\ auditioning' = FALSE             \* control_core.rs:restore_mix | s.audition = Audition::Idle;
    /\ rpc' = "restored"
    /\ UNCHANGED <<paused, preparing, installed, wantMain, before, pc, tpc>>

ResumeTakesAudition ==
    /\ rpc = "restored"
    /\ installed' = 0                   \* lib.rs:resume_autodj | let previous = state.audition.take();
    /\ rpc' = "taken"
    /\ UNCHANGED <<paused, auditioning, preparing, wantMain, before, pc, tpc>>

ResumeUnmutes ==
    /\ rpc = "taken"
    /\ paused' = FALSE                  \* control_core.rs:resume_autodj | paused.store(false, Ordering::Relaxed);
    /\ wantMain' = TRUE                 \* control_core.rs:resume_autodj | session.paused = false;
    /\ rpc' = "idle"
    /\ UNCHANGED <<auditioning, preparing, installed, before, pc, tpc>>

PressPause ==
    /\ tpc = "idle"
    /\ ~BannerShown                     \* transportMode.ts | if (auditioning) return "off";
    /\ Serialize => ~CommandBusy           \* lib.rs:toggle_pause | let _audition = self.core.try_audition_lock()?;
    /\ ~auditioning /\ ~preparing       \* lib.rs:toggle_pause | ensure_pause_allowed(
    /\ tpc' = "checked"
    /\ UNCHANGED <<paused, auditioning, preparing, installed, wantMain, before, pc, rpc>>

PauseFlips ==
    /\ tpc = "checked"
    /\ paused' = ~paused                \* control_core.rs:change_pause | !paused.fetch_xor(true, Ordering::Relaxed)
    /\ wantMain' = paused
    /\ tpc' = "idle"
    /\ UNCHANGED <<auditioning, preparing, installed, before, pc, rpc>>

Reader == (\E r \in Req : Listen(r)) \/ PressResume \/ PressPause

System ==
    \/ \E r \in Req : BeginDecode(r) \/ EndDecode(r)
    \/ \E r \in Req : PrepareFails(r)
    \/ \E r \in Req : RaiseAuditioning(r)
    \/ \E r \in Req : SwapInAudition(r)
    \/ \E r \in Req : UnmuteAudition(r)
    \/ \E r \in Req : EndPreparing(r)
    \/ ResumeMutes \/ ResumeClearsAuditioning \/ ResumeTakesAudition \/ ResumeUnmutes
    \/ PauseFlips

Next == Reader \/ System

Spec == Init /\ [][Next]_vars

Settled == ~ENABLED System

QuietWhilePreparing == Building => ~MainAudible

QueueFollowsListener == (Settled /\ installed = 0) => (MainAudible = wantMain)

BannerMatchesAudition == Settled => (auditioning = (installed # 0))

=============================================================================

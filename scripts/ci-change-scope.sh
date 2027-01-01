#!/bin/sh
# Decide which checks a Checks run needs from the files its change touches.
#
#   frontend                 true when the change can reach the frontend build, its tests
#                            or the browser UI.
#   native                   false when every changed file is frontend or documentation,
#                            which the Rust build and tests do not read.
#   tck                      true for the spec, harness, SUT, playback models, or native
#                            implementation.
#   cycle_reference          true when the change can reach the diagnostic cycle reference
#                            example: the example, transport_fade.rs, build.rs, or the core pin.
#   dev_attribution          true when the change touches dev.sh, dev_source_guard.py,
#                            toolchain/image files, or core commit verification.
#   proof_kani               true when Kani proof inputs change.
#   proof_loom               true when Loom engine snapshot proof inputs change.
#   proof_output_guard       true when any Rust file under src-tauri or output_guard changes.
#   proof_tlc_source_switch  true when SourceSwitch model inputs change.
#   proof_tlc_manual_next    true when ManualNext model inputs change.
#   proof_tlc_audition       true when Audition model inputs change.
#   proof_tlc_transport_phase true when TransportPhase model inputs change.
#   proof_tlc_audio_focus    true when AudioFocus model inputs change.
#   proof_tlc_cache_lifecycle true when CacheLifecycle model inputs change.
#   proofs                   true when any proof_* flag is true.
#   android_apk              true when the Android APK, R8 JNI, or ELF 16 KB check
#                            inputs change.
#
# A range that cannot be determined, and any file not listed here, selects everything.
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)

proof_input() {
    grep -rqF -- "$1" "$root/verification" \
        "$root/scripts/check-playlist-progress.sh" \
        "$root/scripts/check-engine-snapshot.sh" \
        "$root/scripts/check-output-guard.sh" 2>/dev/null
}

enable_all_proofs() {
    proof_kani=true
    proof_loom=true
    proof_output_guard=true
    proof_tlc_source_switch=true
    proof_tlc_manual_next=true
    proof_tlc_audition=true
    proof_tlc_transport_phase=true
    proof_tlc_audio_focus=true
    proof_tlc_cache_lifecycle=true
}

enable_all_tlc() {
    proof_tlc_source_switch=true
    proof_tlc_manual_next=true
    proof_tlc_audition=true
    proof_tlc_transport_phase=true
    proof_tlc_audio_focus=true
    proof_tlc_cache_lifecycle=true
}

enable_everything() {
    frontend=true
    native=true
    tck=true
    cycle_reference=true
    dev_attribution=true
    android_apk=true
    enable_all_proofs
}

classify() {
    frontend=false
    native=false
    tck=false
    cycle_reference=false
    dev_attribution=false
    android_apk=false
    proof_kani=false
    proof_loom=false
    proof_output_guard=false
    proof_tlc_source_switch=false
    proof_tlc_manual_next=false
    proof_tlc_audition=false
    proof_tlc_transport_phase=false
    proof_tlc_audio_focus=false
    proof_tlc_cache_lifecycle=false

    while IFS= read -r path; do
        case $path in
            src-tauri/*|funkot-core.commit|rust-toolchain.toml) tck=true ;;
            # Trace validation replays traces on these models. Its TLC pin must match the script's.
            verification/transport_phase/*|verification/audition/*|verification/manual_next/*|\
            verification/audio_focus/*|verification/stream_sleep/*|verification/source_switch/*|\
            verification/check_source_switch.py)
                tck=true ;;
        esac
        # Same inputs as the former android-dependencies.yml pull_request paths.
        case $path in
            package*.json|.npmrc|src-tauri/Cargo.*|shell/Cargo.toml|funkot-core.commit|\
            rust-toolchain.toml|toolchain.versions|src-tauri/gen/android/*|src-tauri/src/*|\
            src-tauri/tauri*.json|src-tauri/build.rs|player-core/*|shell/*|Dockerfile|dev.sh|\
            scripts/check-android-r8-jni.py|scripts/check-apk-elf-16k.py|\
            scripts/check-distribution-identity.py|packaging/distribution-identity.json|\
            .github/workflows/android-dependencies.yml)
                android_apk=true ;;
        esac
        case $path in
            # Before *.md: verification skills and files belong to their proofs.
            .claude/skills/verify-playback-recovery/*|.claude/skills/verify-playback-recovery)
                proof_kani=true ;;
            .claude/skills/verify-engine-snapshot/*|.claude/skills/verify-engine-snapshot)
                proof_loom=true ;;
            .claude/skills/verify-manual-next/*|.claude/skills/verify-manual-next)
                proof_tlc_manual_next=true ;;
            .claude/skills/verify-audition/*|.claude/skills/verify-audition)
                proof_tlc_audition=true ;;
            .claude/skills/verify-transport-phase/*|.claude/skills/verify-transport-phase)
                proof_tlc_transport_phase=true ;;
            .claude/skills/verify-audio-focus/*|.claude/skills/verify-audio-focus)
                proof_tlc_audio_focus=true ;;
            # A recipe for the Android app; no proof reads it.
            .claude/skills/verify-android-app/*|.claude/skills/verify-android-app) ;;
            .claude/skills/verify-*)
                enable_all_proofs ;;

            verification/Dockerfile)
                proof_kani=true
                proof_loom=true ;;
            verification/check.py|verification/playlist_progress.rs|verification/queue_progress.rs|verification/playback_recovery.rs)
                proof_kani=true ;;
            verification/engine_snapshot/*)
                proof_loom=true ;;
            verification/output_guard/*)
                proof_output_guard=true ;;
            verification/check_source_switch.py|verification/test_source_switch_result.py)
                enable_all_tlc ;;
            verification/source_switch/*)
                proof_tlc_source_switch=true ;;
            verification/check_manual_next.py|verification/test_manual_next.py|verification/manual_next/*)
                proof_tlc_manual_next=true ;;
            verification/check_audition.py|verification/test_audition_source.py|verification/audition/*)
                proof_tlc_audition=true ;;
            verification/check_transport_phase.py|verification/test_transport_phase.py|verification/transport_phase/*)
                proof_tlc_transport_phase=true
                proof_tlc_audio_focus=true
                proof_tlc_manual_next=true ;;
            verification/check_audio_focus.py|verification/test_audio_focus.py|verification/audio_focus/*)
                proof_tlc_audio_focus=true ;;
            verification/check_cache_lifecycle.py|verification/cache_lifecycle/*)
                proof_tlc_cache_lifecycle=true ;;
            verification/*)
                enable_everything ;;

            tck/persistence_progress.json)
                proof_kani=true
                tck=true ;;
            spec/*|tck/*|.ael/*)
                tck=true ;;
            player-core/src/control_core.rs|player-core/src/ports/driven/core_engine.rs)
                native=true
                tck=true
                proof_tlc_manual_next=true
                proof_tlc_transport_phase=true
                proof_tlc_audition=true
                proof_tlc_audio_focus=true ;;
            player-core/src/transport_fade.rs)
                native=true
                tck=true
                cycle_reference=true
                proof_output_guard=true ;;
            player-core/src/engine_observation.rs|player-core/src/render_step.rs)
                native=true
                tck=true
                proof_output_guard=true
                proof_loom=true
                if [ "$path" = player-core/src/render_step.rs ]; then
                    proof_tlc_manual_next=true
                    proof_tlc_transport_phase=true
                fi ;;
            player-core/src/playlist_progress.rs|player-core/src/queue_progress.rs|player-core/src/playback_recovery.rs|player-core/src/playback_state.rs)
                proof_kani=true
                native=true
                tck=true
                proof_output_guard=true
                proof_tlc_source_switch=true ;;
            player-core/src/playlists.rs|player-core/src/queue.rs|player-core/src/store.rs|player-core/src/ports/driven/persistence.rs|player-core/src/supply_queue.rs)
                proof_tlc_source_switch=true
                native=true
                tck=true
                proof_output_guard=true ;;
            player-core/src/output_guard.rs)
                native=true
                tck=true
                proof_output_guard=true ;;
            player-core/*)
                native=true
                tck=true ;;
            docs/*|.claude/*|*.md|LICENSE|packaging/msix/*) ;;

            package.json|package-lock.json|.npmrc|vite.config.ts|svelte.config.js|tsconfig.json|playwright.config.mjs)
                frontend=true ;;

            src/*|tests/*|public/*|index.html|scripts/*.mjs|scripts/*.cjs|scripts/licenses/*)
                frontend=true
                if grep -rqF -- "$path" "$root/verification/audition" "$root/verification/check_audition.py" 2>/dev/null; then
                    proof_tlc_audition=true
                elif proof_input "$path"; then
                    enable_all_proofs
                fi ;;

            scripts/check-playlist-progress.sh)
                proof_kani=true ;;
            scripts/check-engine-snapshot.sh)
                proof_loom=true ;;
            scripts/check-output-guard.sh)
                proof_output_guard=true ;;
            scripts/keep_built_crates.py|shell/*)
                native=true ;;
            scripts/check-rust-toolchain.sh|scripts/ael.sh|scripts/android-interruption.py) ;;
            dev.sh|scripts/dev_source_guard.py|scripts/test-dev-source-attribution.py|scripts/check-funkot-core-commit.sh)
                native=true
                dev_attribution=true ;;
            Dockerfile|toolchain.versions)
                frontend=true
                native=true
                dev_attribution=true ;;
            rust-toolchain.toml)
                frontend=true
                native=true
                dev_attribution=true
                proof_loom=true
                proof_output_guard=true ;;
            funkot-core.commit)
                frontend=true
                native=true
                cycle_reference=true
                proof_tlc_source_switch=true
                proof_tlc_cache_lifecycle=true ;;

            src-tauri/Cargo.toml|src-tauri/Cargo.lock|src-tauri/deny.toml|src-tauri/.cargo/*)
                native=true ;;
            src-tauri/tauri.conf.json|src-tauri/capabilities/*|src-tauri/icons/*|src-tauri/resources/*|src-tauri/tests/*)
                native=true ;;
            src-tauri/examples/*|src-tauri/build.rs)
                native=true
                cycle_reference=true
                case $path in
                    *.rs) proof_output_guard=true ;;
                esac ;;
            src-tauri/src/*)
                native=true
                proof_output_guard=true
                case $path in
                    src-tauri/src/playlist_service.rs)
                        proof_loom=true
                        proof_tlc_source_switch=true ;;
                    src-tauri/src/playlist_service/tests.rs)
                        proof_loom=true
                        proof_tlc_source_switch=true
                        proof_tlc_cache_lifecycle=true ;;
                    src-tauri/src/store.rs)
                        proof_tlc_source_switch=true ;;
                    src-tauri/src/lib.rs)
                        proof_loom=true
                        proof_tlc_source_switch=true
                        proof_tlc_manual_next=true
                        proof_tlc_audition=true
                        proof_tlc_transport_phase=true
                        proof_tlc_audio_focus=true ;;
                esac ;;
            *)
                enable_everything ;;
        esac
    done

    proofs=false
    if [ "$proof_kani" = true ] || [ "$proof_loom" = true ] || [ "$proof_output_guard" = true ] || \
       [ "$proof_tlc_source_switch" = true ] || [ "$proof_tlc_manual_next" = true ] || \
       [ "$proof_tlc_audition" = true ] || [ "$proof_tlc_transport_phase" = true ] || \
       [ "$proof_tlc_audio_focus" = true ] || [ "$proof_tlc_cache_lifecycle" = true ]; then
        proofs=true
    fi

    printf 'frontend=%s\nnative=%s\ncycle_reference=%s\ndev_attribution=%s\n' \
        "$frontend" "$native" "$cycle_reference" "$dev_attribution"
    printf 'proof_kani=%s\nproof_loom=%s\nproof_output_guard=%s\n' \
        "$proof_kani" "$proof_loom" "$proof_output_guard"
    printf 'proof_tlc_source_switch=%s\nproof_tlc_manual_next=%s\nproof_tlc_audition=%s\nproof_tlc_transport_phase=%s\nproof_tlc_audio_focus=%s\nproof_tlc_cache_lifecycle=%s\n' \
        "$proof_tlc_source_switch" "$proof_tlc_manual_next" "$proof_tlc_audition" "$proof_tlc_transport_phase" "$proof_tlc_audio_focus" "$proof_tlc_cache_lifecycle"
    printf 'proofs=%s\ntck=%s\nandroid_apk=%s\n' "$proofs" "$tck" "$android_apk"
}

base() {
    default=origin/${DEFAULT_BRANCH:-main}
    case ${GITHUB_EVENT_NAME:-} in
        pull_request)
            git merge-base "origin/$GITHUB_BASE_REF" HEAD ;;
        push)
            case ${GITHUB_REF:-} in
                "refs/heads/${DEFAULT_BRANCH:-main}")
                    git rev-parse --verify --quiet "${BEFORE:-}^{commit}" ;;
                refs/heads/*)
                    git merge-base "$default" HEAD ;;
                *)
                    return 1 ;;
            esac ;;
        *)
            return 1 ;;
    esac
}

if [ "${1:-}" = --classify ]; then
    classify
    exit
fi

# Comparing names alone keeps a checkout without old file contents from fetching them.
if from=$(base 2>/dev/null) && files=$(git diff --name-only --no-renames "$from" HEAD 2>/dev/null); then
    echo "changed since $from:" >&2
    printf '%s\n' "$files" | sed 's/^/  /' >&2
    result=$(printf '%s\n' "$files" | sed '/^$/d' | classify)
else
    echo "change range unknown; selecting every check" >&2
    result=$(classify << 'ALL'
__unknown__
ALL
)
fi
printf '%s\n' "$result"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf '%s\n' "$result" >> "$GITHUB_OUTPUT"
fi

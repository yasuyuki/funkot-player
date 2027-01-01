#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
scope="$root/scripts/ci-change-scope.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

flags() {
    frontend=false
    native=false
    cycle_reference=false
    dev_attribution=false
    proof_kani=false
    proof_loom=false
    proof_output_guard=false
    proof_tlc_source_switch=false
    proof_tlc_manual_next=false
    proof_tlc_audition=false
    proof_tlc_transport_phase=false
    proof_tlc_audio_focus=false
    proof_tlc_cache_lifecycle=false
    proofs=false
    tck=false
    android_apk=false
    for arg in "$@"; do
        case $arg in
            all)
                frontend=true native=true cycle_reference=true dev_attribution=true
                proof_kani=true proof_loom=true proof_output_guard=true
                proof_tlc_source_switch=true proof_tlc_manual_next=true
                proof_tlc_audition=true proof_tlc_transport_phase=true
                proof_tlc_audio_focus=true proof_tlc_cache_lifecycle=true proofs=true tck=true
                android_apk=true ;;
            *=*)
                eval "$arg" ;;
        esac
    done
    case "$proof_kani$proof_loom$proof_output_guard$proof_tlc_source_switch$proof_tlc_manual_next$proof_tlc_audition$proof_tlc_transport_phase$proof_tlc_audio_focus$proof_tlc_cache_lifecycle" in
        *true*) proofs=true ;;
    esac
    printf 'frontend=%s native=%s cycle_reference=%s dev_attribution=%s proof_kani=%s proof_loom=%s proof_output_guard=%s proof_tlc_source_switch=%s proof_tlc_manual_next=%s proof_tlc_audition=%s proof_tlc_transport_phase=%s proof_tlc_audio_focus=%s proof_tlc_cache_lifecycle=%s proofs=%s tck=%s android_apk=%s ' \
        "$frontend" "$native" "$cycle_reference" "$dev_attribution" \
        "$proof_kani" "$proof_loom" "$proof_output_guard" \
        "$proof_tlc_source_switch" "$proof_tlc_manual_next" "$proof_tlc_audition" "$proof_tlc_transport_phase" "$proof_tlc_audio_focus" "$proof_tlc_cache_lifecycle" "$proofs" "$tck" "$android_apk"
}

expect() {
    want=$1
    label=$2
    got=$(tr '\n' ' ')
    if [ "$got" != "$want" ]; then
        echo "$label: expected '$want', got '$got'" >&2
        exit 1
    fi
}

classified() {
    printf '%s\n' "$@" | "$scope" --classify
}

none=$(flags)
frontend_only=$(flags frontend=true)
everything=$(flags all)

classified docs/ui-design.md README.md .claude/skills/ui-design/SKILL.md LICENSE \
    packaging/msix/Package.appxmanifest packaging/msix/README.md packaging/msix/scripts/pack-msix.ps1 \
    | expect "$none" 'documentation and msix packaging'

classified src/App.svelte tests/ui/queue-ui.spec.mjs docs/ui-design.md README.md \
    src/lib/locale.ts scripts/verified-capture.test.cjs scripts/licenses.mjs scripts/licenses/about.toml \
    | expect "$frontend_only" 'frontend and docs'

classified vite.config.ts index.html public/icon.svg package.json package-lock.json .npmrc \
    | expect "$(flags frontend=true android_apk=true)" 'frontend configuration and npm manifests'

classified src/components/PlaybackBar.svelte \
    | expect "$(flags frontend=true proof_tlc_audition=true)" 'frontend file audition reads'

classified src/lib/transportMode.ts \
    | expect "$(flags frontend=true proof_tlc_audition=true)" 'transportMode file audition reads'

classified .claude/skills/verify-audition/SKILL.md \
    | expect "$(flags proof_tlc_audition=true)" 'audition proof skill'

classified .claude/skills/verify-manual-next/SKILL.md \
    | expect "$(flags proof_tlc_manual_next=true)" 'manual next proof skill'

classified .claude/skills/verify-unknown/SKILL.md \
    | expect "$(flags proof_kani=true proof_loom=true proof_output_guard=true proof_tlc_source_switch=true proof_tlc_manual_next=true proof_tlc_audition=true proof_tlc_transport_phase=true proof_tlc_audio_focus=true proof_tlc_cache_lifecycle=true)" 'unknown verify skill'

classified package.json package-lock.json src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json \
    packaging/msix/Package.appxmanifest packaging/msix/scripts/pack-msix.ps1 packaging/msix/README.md docs/store-submission.md \
    | expect "$(flags frontend=true native=true tck=true android_apk=true)" 'release version bump files'

classified src-tauri/Cargo.lock src-tauri/Cargo.toml src-tauri/deny.toml src-tauri/.cargo/config.toml \
    | expect "$(flags native=true tck=true android_apk=true)" 'cargo lock and manifest only'

classified shell/Cargo.toml shell/build.rs shell/src/lib.rs scripts/keep_built_crates.py \
    | expect "$(flags native=true android_apk=true)" 'app shell crate'

classified src-tauri/tauri.conf.json src-tauri/capabilities/default.json src-tauri/icons/icon.png src-tauri/tests/a.rs \
    | expect "$(flags native=true tck=true android_apk=true)" 'tauri config and non-src native files'

classified src-tauri/src/mix_duration.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true android_apk=true)" 'general rust source'

classified player-core/src/output_guard.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true android_apk=true)" 'output guard source'

for module in playlist_progress queue_progress playback_recovery playback_state; do
    classified "player-core/src/$module.rs" \
        | expect "$(flags native=true tck=true proof_output_guard=true proof_kani=true proof_tlc_source_switch=true android_apk=true)" "$module source"
done

classified tck/persistence_progress.json \
    | expect "$(flags tck=true proof_kani=true)" 'progress decision vectors'

classified player-core/src/supply_queue.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_tlc_source_switch=true android_apk=true)" 'supply queue source'

classified player-core/src/control_core.rs \
    | expect "$(flags native=true tck=true proof_tlc_manual_next=true proof_tlc_transport_phase=true proof_tlc_audition=true proof_tlc_audio_focus=true android_apk=true)" 'playback orchestration'

classified player-core/src/render_step.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_loom=true proof_tlc_manual_next=true proof_tlc_transport_phase=true android_apk=true)" 'shared render callback'

classified player-core/src/engine_observation.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_loom=true android_apk=true)" 'engine observation source'

classified src-tauri/src/playlist_service.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_loom=true proof_tlc_source_switch=true android_apk=true)" 'playlist service source'

classified src-tauri/src/playlist_service/tests.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_loom=true proof_tlc_source_switch=true proof_tlc_cache_lifecycle=true android_apk=true)" 'playlist service tests source'

classified src-tauri/src/lib.rs \
    | expect "$(flags native=true tck=true proof_output_guard=true proof_loom=true proof_tlc_source_switch=true proof_tlc_manual_next=true proof_tlc_audition=true proof_tlc_transport_phase=true proof_tlc_audio_focus=true android_apk=true)" 'lib.rs'

classified src/App.svelte src-tauri/src/mix_duration.rs \
    | expect "$(flags frontend=true native=true tck=true proof_output_guard=true android_apk=true)" 'frontend and general rust'

classified player-core/src/transport_fade.rs \
    | expect "$(flags native=true tck=true cycle_reference=true proof_output_guard=true android_apk=true)" 'transport fade'

classified src-tauri/examples/diagnostic_cycle_reference.rs \
    | expect "$(flags native=true tck=true cycle_reference=true proof_output_guard=true)" 'cycle reference example'

classified src-tauri/build.rs \
    | expect "$(flags native=true tck=true cycle_reference=true proof_output_guard=true android_apk=true)" 'build script'

classified dev.sh scripts/dev_source_guard.py scripts/test-dev-source-attribution.py scripts/check-funkot-core-commit.sh \
    | expect "$(flags native=true dev_attribution=true android_apk=true)" 'dev attribution scripts'

classified Dockerfile toolchain.versions \
    | expect "$(flags frontend=true native=true dev_attribution=true android_apk=true)" 'toolchain and dockerfile'

classified rust-toolchain.toml \
    | expect "$(flags frontend=true native=true tck=true dev_attribution=true proof_loom=true proof_output_guard=true android_apk=true)" 'rust-toolchain pin'

classified scripts/check-rust-toolchain.sh \
    | expect "$none" 'rust toolchain invariant script'

classified scripts/ael.sh scripts/android-interruption.py \
    | expect "$none" 'AEL and device scripts'

for file in .ael/system.k .ael/ael.pins spec/README.md spec/schemas/tck-wire.schema.json tck/runner.py; do
    classified "$file" | expect "$(flags tck=true)" "$file"
done

classified player-core/Cargo.toml player-core/src/lib.rs player-core/src/bin/tck_sut.rs \
    | expect "$(flags native=true tck=true android_apk=true)" 'player core and headless SUT'

classified funkot-core.commit \
    | expect "$(flags frontend=true native=true tck=true cycle_reference=true proof_tlc_source_switch=true proof_tlc_cache_lifecycle=true android_apk=true)" 'core commit pin'

classified src-tauri/gen/android/app/build.gradle.kts \
    | expect "$everything" 'android gradle project'

classified scripts/check-android-r8-jni.py scripts/check-apk-elf-16k.py \
    scripts/check-distribution-identity.py packaging/distribution-identity.json \
    .github/workflows/android-dependencies.yml \
    | expect "$everything" 'android apk check inputs'

classified spec/README.md tck/runner.py scripts/ael.sh docs/ui-design.md \
    | expect "$(flags tck=true)" 'spec, harness, and unrelated scripts skip android apk'

classified verification/check.py verification/playlist_progress.rs \
    | expect "$(flags proof_kani=true)" 'kani harness'

classified verification/Dockerfile \
    | expect "$(flags proof_kani=true proof_loom=true)" 'verification dockerfile'

classified verification/engine_snapshot/check.py \
    | expect "$(flags proof_loom=true)" 'loom verifier'

classified verification/output_guard/check.py \
    | expect "$(flags proof_output_guard=true)" 'output guard verifier'

classified verification/check_source_switch.py \
    | expect "$(flags tck=true proof_tlc_source_switch=true proof_tlc_manual_next=true proof_tlc_audition=true proof_tlc_transport_phase=true proof_tlc_audio_focus=true proof_tlc_cache_lifecycle=true)" 'shared tlc runner'

classified verification/check_transport_phase.py \
    | expect "$(flags proof_tlc_transport_phase=true proof_tlc_audio_focus=true proof_tlc_manual_next=true)" 'transport phase and shared function parser'

classified verification/check_audio_focus.py verification/audio_focus/AudioFocus.tla \
    .claude/skills/verify-audio-focus/SKILL.md .claude/skills/verify-android-app/SKILL.md \
    | expect "$(flags tck=true proof_tlc_audio_focus=true)" 'audio focus model and skills'

classified verification/manual_next/ManualNextPortTrace.tla \
    | expect "$(flags tck=true proof_tlc_manual_next=true)" 'manual Next trace model'

classified verification/source_switch/SourceSwitchTrace.tla \
    | expect "$(flags tck=true proof_tlc_source_switch=true)" 'source switch trace model'

classified verification/audition/AuditionTrace.tla \
    | expect "$(flags tck=true proof_tlc_audition=true)" 'audition trace model'

for file in .github/workflows/checks.yml scripts/ci-change-scope.sh verification/model.tla; do
    classified docs/a.md "$file" | expect "$everything" "$file"
done
"$scope" --classify < /dev/null | expect "$none" 'no changed file'

repo="$tmp/repo"
git init -q "$repo"
git -C "$repo" config user.email test@example.invalid
git -C "$repo" config user.name test
commit() {
    mkdir -p "$repo/$(dirname "$1")"
    echo "$2" > "$repo/$1"
    git -C "$repo" add "$1"
    git -C "$repo" commit -qm "$1"
}
commit src-tauri/src/lib.rs base
main=$(git -C "$repo" rev-parse HEAD)
git -C "$repo" update-ref refs/remotes/origin/main "$main"
resolved() {
    (cd "$repo" && env -u GITHUB_OUTPUT "$@" "$scope" 2>/dev/null)
}
topic() {
    resolved GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/topic
}

commit src/App.svelte first
topic | expect "$frontend_only" 'frontend topic'
commit src-tauri/src/mix_duration.rs changed
commit src/App.svelte second
topic | expect "$(flags frontend=true native=true tck=true proof_output_guard=true android_apk=true)" 'a later frontend push keeps the topic native'

before=$(git -C "$repo" rev-parse HEAD)
commit docs/note.md note
resolved GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main BEFORE="$before" | expect "$none" 'main push range'
resolved GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main BEFORE="$main" | expect "$(flags frontend=true native=true tck=true proof_output_guard=true android_apk=true)" 'main push of a merged topic'
resolved GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main \
    BEFORE=0000000000000000000000000000000000000000 | expect "$everything" 'main push without a previous commit'
resolved GITHUB_EVENT_NAME=push GITHUB_REF=refs/tags/v1.0.0 | expect "$everything" 'tag push'
resolved GITHUB_EVENT_NAME=pull_request GITHUB_BASE_REF=main | expect "$(flags frontend=true native=true tck=true proof_output_guard=true android_apk=true)" 'pull request'
resolved GITHUB_EVENT_NAME=pull_request GITHUB_BASE_REF=absent | expect "$everything" 'pull request without its base'
resolved GITHUB_EVENT_NAME=workflow_dispatch | expect "$everything" 'other event'

out="$tmp/output"
(cd "$repo" && GITHUB_OUTPUT="$out" GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/topic "$scope" >/dev/null 2>&1)
expect "$(flags frontend=true native=true tck=true proof_output_guard=true android_apk=true)" 'step output' < "$out"

echo "ci-change-scope tests: OK"

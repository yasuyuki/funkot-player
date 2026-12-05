#!/bin/sh
# Decide which checks a Checks run needs from the files its change touches.
#
#   frontend         true when the change can reach the frontend build, its tests
#                    or the browser UI.
#   native           false when every changed file is frontend or documentation,
#                    which the Rust build and tests do not read.
#   proofs           true when the change can reach a model check or proof: any
#                    native change, a frontend file that verification/ or a
#                    scripts/check-*.sh names, or a .claude/skills/verify-* skill.
#   cycle_reference  true when the change can reach the diagnostic cycle reference
#                    example: the example, transport_fade.rs, the core pin or the
#                    build setup.
#
# A range that cannot be determined, and any file not listed here, selects everything.
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)

# A frontend file a proof reads is named by its repository path in the proof's sources.
proof_input() {
    grep -rqF -- "$1" "$root/verification" "$root"/scripts/check-*.sh
}

classify() {
    frontend=false
    native=false
    proofs=false
    cycle_reference=false
    while IFS= read -r path; do
        case $path in
            # Before *.md: a proof's own SKILL.md is part of that proof.
            verification/*)
                frontend=true
                native=true
                cycle_reference=true ;;
            .claude/skills/verify-*)
                proofs=true ;;
            docs/*|.claude/*|*.md|LICENSE) ;;
            src/*|tests/*|public/*|index.html)
                frontend=true
                if proof_input "$path"; then proofs=true; fi ;;
            vite.config.ts|svelte.config.js|tsconfig.json|playwright.config.mjs)
                frontend=true ;;
            src-tauri/examples/*|src-tauri/src/transport_fade.rs)
                native=true
                cycle_reference=true ;;
            src-tauri/src/*|src-tauri/tests/*|src-tauri/capabilities/*|src-tauri/tauri.conf.json)
                native=true ;;
            *)
                frontend=true
                native=true
                cycle_reference=true ;;
        esac
    done
    if [ "$native" = true ]; then proofs=true; fi
    printf 'frontend=%s\nnative=%s\nproofs=%s\ncycle_reference=%s\n' "$frontend" "$native" "$proofs" "$cycle_reference"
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

if from=$(base 2>/dev/null) && files=$(git diff --name-only "$from" HEAD 2>/dev/null); then
    echo "changed since $from:" >&2
    printf '%s\n' "$files" | sed 's/^/  /' >&2
    result=$(printf '%s\n' "$files" | sed '/^$/d' | classify)
else
    echo "change range unknown; selecting every check" >&2
    result=$(printf 'frontend=true\nnative=true\nproofs=true\ncycle_reference=true\n')
fi
printf '%s\n' "$result"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf '%s\n' "$result" >> "$GITHUB_OUTPUT"
fi

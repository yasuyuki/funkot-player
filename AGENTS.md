# AI workspace boundary

AI tools may change only the `funkot-player` member declared by the selected `funkot-dev` working set's common-parent `WORKING-SET.json`. Resolve it from that manifest rather than hard-coding paths, start from the common parent, and read this file before editing.

Before changing API, CLI, configuration, or persistent-data contracts, follow [the compatibility and data migration policy](docs/development-setup.md#compatibility-and-data-migration).

Start each task with `wl begin` and end it with `wl finish --retire`. Do not access `.secrets/`, copy authentication, or handle signing material; signed release builds are owner-only.

## AEL spec

`.ael/` is the only source for the decisions and contracts it holds. Record a new design decision there as an `ael.Decision`, not under `docs/adr`. Before editing a file, `./scripts/ael.sh contract <file>` prints the rules that apply to it. [Development setup](docs/development-setup.md#ael-spec) covers a failed check and what stays in Markdown.

## Verification triggers

- UI/layout/interaction changes: [.claude/skills/ui-design/SKILL.md](.claude/skills/ui-design/SKILL.md) and [docs/ui-design.md](docs/ui-design.md) (defines the lightweight exception).
- `player-core/src/engine_observation.rs`, its publish calls, or `verification/engine_snapshot` (including condition-only edits or renames): [.claude/skills/verify-engine-snapshot/SKILL.md](.claude/skills/verify-engine-snapshot/SKILL.md).
- Transition audition, `resume_autodj`, pause transport, or `verification/audition`: [.claude/skills/verify-audition/SKILL.md](.claude/skills/verify-audition/SKILL.md).
- Next button (`request_skip_next`, `press_manual_next`, `dispatch_manual_next`, `publish_next_state`, `forget_discarded_manual_next`, `LIBRARY_ANALYSIS_BUSY` handshake) or `verification/manual_next`: [.claude/skills/verify-manual-next/SKILL.md](.claude/skills/verify-manual-next/SKILL.md).
- `player-core/src/playback_recovery.rs`, its call sites in `playback_state.rs`, `verification/playback_recovery.rs`, `verification/check.py`, or `.claude/skills/verify-playback-recovery/`: [.claude/skills/verify-playback-recovery/SKILL.md](.claude/skills/verify-playback-recovery/SKILL.md).
- Source-switch/startup transaction ordering in `src-tauri/src/playlist_service.rs`, queue/session publication, or `verification/source_switch`: [verification/source_switch/SKILL.md](verification/source_switch/SKILL.md).
- `isolated_source_fixture`, `funkot-core.commit`, or `verification/cache_lifecycle`: [verification/cache_lifecycle/SKILL.md](verification/cache_lifecycle/SKILL.md).
- `PlaybackService.kt`, `toggle_pause`, `onNativeControl`, or `verification/audio_focus`: [.claude/skills/verify-audio-focus/SKILL.md](.claude/skills/verify-audio-focus/SKILL.md) for the order of calls and presses, and [.claude/skills/verify-android-app/SKILL.md](.claude/skills/verify-android-app/SKILL.md) for the real app on an emulator.
- `player-core/src/output_guard.rs`, any `build_output_stream` call, device-buffer writes after engine render, or `verification/output_guard`: [verification/output_guard/SKILL.md](verification/output_guard/SKILL.md).

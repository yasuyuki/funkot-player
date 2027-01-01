import ael.impl
import ael.ref

impl.Bind(ref.component("webview_ui")) {owns = [impl.glob("src/**"), impl.glob("public/**")]}

impl.Bind(ref.component("webview_ui").operation("choose_control_size")) {
    code = [impl.symbol("applyDensity"), impl.symbol("readDensityPreference")]
    verified_by = [
        impl.file("src/lib/density.test.mjs", purpose = "Reads, applies and saves the override, including blocked storage.")
        impl.symbol("lists_start_near_the_top_and_controls_match_the_input_kind", purpose = "Measures controls and rows for each pointer kind.")
        impl.symbol("the_control_size_override_replaces_the_pointer_default_and_persists")
        impl.symbol("contract_control_size_follows_the_input_kind", file = "tests/ui-contract/density.spec.mjs")
    ]
}

impl.Bind(ref.component("webview_ui").operation("schedule_observation")) {
    code = [impl.symbol("observationSchedule")]
    verified_by = [impl.file("src/lib/observation-policy.test.mjs", purpose = "Compares the exact intervals for every state named here.")]
}

impl.Bind(ref.component("webview_ui").operation("pause_webview_timers")) {
    code = [impl.file("src-tauri/gen/android/app/src/main/java/jp/hatsuboshi/funkotplayer/MainActivity.kt")]
    unverified = [impl.Gap {reason = "AEL does not parse Kotlin and no test covers these activity callbacks."}]
}

impl.Bind(ref.component("webview_ui").operation("choose_locale")) {
    code = [impl.symbol("detectLocale"), impl.symbol("PlayerStore::doSetLocale", file = "src/lib/state.svelte.ts")]
    verified_by = [
        impl.file("src/lib/locale.test.mjs", purpose = "Drops a region, maps in to id, and falls back to English.")
        impl.symbol("contract_menu_language_calls_set_locale_and_applies", file = "tests/ui-contract/locale.spec.mjs")
        impl.symbol("a_saved_locale_is_read_back_after_a_restart", purpose = "Saves a locale and reads it from a copy of the files on disk.")
    ]
}

impl.Bind(ref.requirement("FP-UI-001")) {
    verified_by = [
        impl.symbol("contract_screen_skeleton_keeps_navigation_work_and_playback", file = "tests/ui-contract/skeleton.spec.mjs")
        impl.symbol("contract_wide_dock_matches_up_next", file = "tests/ui-contract/skeleton.spec.mjs")
    ]
}

impl.Bind(ref.requirement("FP-UI-002")) {
    verified_by = [
        impl.symbol("contract_library_detail_editor_and_up_next_show_required_actions", file = "tests/ui-contract/screens.spec.mjs")
    ]
}

impl.Bind(ref.requirement("FP-UI-003")) {
    verified_by = [
        impl.symbol("contract_control_size_follows_the_input_kind", file = "tests/ui-contract/density.spec.mjs")
        impl.symbol("the_control_size_override_replaces_the_pointer_default_and_persists")
    ]
}

impl.Bind(ref.requirement("FP-UI-004")) {
    verified_by = [
        impl.file("src/lib/locale.test.mjs", purpose = "Drops a region, maps in to id, and falls back to English.")
        impl.symbol("contract_menu_language_calls_set_locale_and_applies", file = "tests/ui-contract/locale.spec.mjs")
    ]
}

impl.Bind(ref.requirement("FP-UI-005")) {
    verified_by = [
        impl.symbol("contract_failed_setting_save_keeps_the_visible_value", file = "tests/ui-contract/errors.spec.mjs")
        impl.symbol("contract_boundary_failure_shows_alert_and_retry", file = "tests/ui-contract/errors.spec.mjs")
        impl.symbol("contract_scan_save_warning_keeps_readable_tracks", file = "tests/ui-contract/errors.spec.mjs")
        impl.symbol("a_scan_persistence_warning_keeps_readable_tracks_visible_and_leaves_a_retry_available")
    ]
}

impl.Bind(ref.requirement("FP-UI-006")) {
    verified_by = [
        impl.file("spec/ui-density.json", purpose = "Lower limits for control size, reachability, visible rows, 200% text and truncation.")
        impl.file("tck/test_schemas.py", purpose = "Validates the density JSON against ui-density.schema.json.")
        impl.symbol("contract_density_limits_hold_on_this_viewport", file = "tests/ui-contract/density.spec.mjs")
        impl.symbol("contract_enlarged_text_does_not_clip_or_block_controls", file = "tests/ui-contract/enlarge.spec.mjs")
        impl.symbol("contract_overlays_stay_inside_the_safe_area", file = "tests/ui-contract/safe-area.spec.mjs")
    ]
    unverified = [impl.Gap {reason = "The browser fixture cannot prove Android system bars, a physical cutout or WebView text zoom. Safe-area insets and 200% font size are simulated."}]
}

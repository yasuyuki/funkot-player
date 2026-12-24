import ael
import ael.impl
import ael.ref

ael.Component("webview_ui") {
    title = "WebView UI"
    statement = "Shows the library, playback and editors, and sends the user's actions to the native player."
}

ael.Component("native_player") {
    title = "Native player"
    statement = "Scans the library, selects tracks and plays them through the audio engine."
}

impl.Bind(ref.component("webview_ui")) {owns = [impl.glob("src/**"), impl.glob("public/**")]}
impl.Bind(ref.component("native_player")) {owns = [impl.glob("src-tauri/src/**"), impl.glob("shell/src/**")]}

ael.Operation(ref.component("webview_ui"), "choose_control_size") {
    title = "Choose control size"
    statement = "The primary pointer selects the control size unless the user overrides it in the ⋮ menu."
    errors = {
        unreadable_preference = "An absent, unknown or unreadable stored preference follows the pointer."
        unwritable_preference = "The choice applies to the current screen even when it cannot be stored."
    }
}

impl.Bind(ref.component("webview_ui").operation("choose_control_size")) {
    code = [impl.symbol("applyDensity"), impl.symbol("readDensityPreference")]
    verified_by = [
        impl.file("src/lib/density.test.mjs", purpose = "Reads, applies and saves the override, including blocked storage.")
        impl.symbol("lists_start_near_the_top_and_controls_match_the_input_kind", purpose = "Measures controls and rows for each pointer kind.")
        impl.symbol("the_control_size_override_replaces_the_pointer_default_and_persists")
    ]
}

ael.Decision("control_size_follows_input_kind") {
    title = "Control size follows input kind"
    statement = "The kind of primary pointer, not the screen width, selects between a mouse size and a touch size."
    description = """The mouse size has 28px controls and 40px rows. The touch size has 44px controls and 48px rows.
The mouse size exceeds the 24px minimum of WCAG 2.5.8 and does not meet the 44px of 2.5.5. The touch size meets both.
A touch-screen PC usually reports a fine primary pointer, so it gets the mouse size until the user picks the touch size in the ⋮ menu."""
    rationale = """One 44px size for every input pushed the Library list on desktop to 53% of the viewport height and left six visible rows.
Android keeps the same screen with the touch size, so there is no second layout to maintain."""
    governs = [ref.component("webview_ui").operation("choose_control_size")]
    rejected_alternatives = {
        keep_44px_everywhere = "Recomposing the screen moved the narrow Library list from 544px to 116px, but desktop rows and toolbars stayed large and a DJ mode with many controls would not fit."
        choose_by_width = "A narrow desktop window would get touch controls and a wide tablet would get mouse controls."
        separate_android_screen = "The two layouts would differ only in size, but each would need its own design and tests."
    }
}

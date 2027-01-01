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

ael.Component("output_suspension") {
    title = "Output suspension"
    statement = "Decides when the audio thread may suspend the output stream and wakes that thread."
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

ael.Operation(ref.component("output_suspension"), "suspend_stream") {
    title = "Suspend the output stream"
    statement = "Allows suspension only after a pause fade has finished with no audition or audition preparation active."
    description = "While the stream is suspended, the audio thread skips callback-stall tracking and waits up to 60 seconds for a wake signal."
}

impl.Bind(ref.component("output_suspension").operation("suspend_stream")) {
    code = [impl.symbol("should_suspend_stream")]
    verified_by = [impl.symbol("suspends_only_when_paused_silent_and_unobserved", purpose = "Changes each condition on its own and expects no suspension.")]
}

ael.Operation(ref.component("output_suspension"), "wake_audio_thread") {
    title = "Wake the audio thread"
    statement = "Play, resume, start and audition wake the waiting audio thread at once."
    errors = {
        resume_failed = "When stream.play() fails, the disconnect and reopen path recovers the stream."
    }
}

impl.Bind(ref.component("output_suspension").operation("wake_audio_thread")) {
    code = [impl.symbol("StreamWake::notify"), impl.symbol("StreamWake::wait_since")]
    verified_by = [
        impl.symbol("stream_wake_returns_immediately_on_notify_during_wait")
        impl.symbol("stream_wake_does_not_lose_notify_before_wait")
        impl.symbol("test_resume_failed_recovers", file = "tck/conformance.py")
    ]
}

ael.Operation(ref.component("native_player"), "open_output") {
    title = "Open the output stream"
    statement = "On Android, requests a fixed buffer of 2048 frames and falls back to the default size."
    errors = {
        fixed_size_rejected = "Opening continues with the default buffer size and logs the chosen size."
    }
}

ael.Operation(ref.component("webview_ui"), "schedule_observation") {
    title = "Schedule playback observation"
    statement = "Selects how often the UI polls playback from its visibility and the playback state."
    description = """A hidden UI neither polls nor ticks.
While playing, it polls every 2 seconds and ticks every second.
While paused, idle or failed, it polls every 5 seconds without ticks.
While starting, stalled, disconnected, auditioning or waiting for a skip, it polls every 500 ms without ticks."""
}

impl.Bind(ref.component("webview_ui").operation("schedule_observation")) {
    code = [impl.symbol("observationSchedule")]
    verified_by = [impl.file("src/lib/observation-policy.test.mjs", purpose = "Compares the exact intervals for every state named here.")]
}

ael.Operation(ref.component("webview_ui"), "pause_webview_timers") {
    title = "Pause WebView timers"
    statement = "Android pauses WebView timers when the activity stops and resumes them when it starts."
}

impl.Bind(ref.component("webview_ui").operation("pause_webview_timers")) {
    code = [impl.file("src-tauri/gen/android/app/src/main/java/jp/hatsuboshi/funkotplayer/MainActivity.kt")]
    unverified = [impl.Gap {reason = "AEL does not parse Kotlin and no test covers these activity callbacks."}]
}

ael.Decision("suspend_when_idle") {
    title = "Suspend output and WebView when idle"
    statement = "Sound output and UI observation stop separately when nothing needs them."
    description = """Audio quality and PitchMode::Preserve stay unchanged.
dumpsys media_session remains the direct indicator of the playing or paused state."""
    rationale = """On low-end Android devices several loops stayed awake with no work to do.
The stream delivered silence after a pause fade, the watchdog woke every second, WebView timers ran after MainActivity.onStop, and the UI polled every 500 ms in every state.
The default Android buffer size also raises the callback wakeup rate on low-latency paths."""
    governs = [
        ref.requirement("FP-AUD-004")
        ref.requirement("FP-ORCH-012")
        ref.component("output_suspension").operation("suspend_stream")
        ref.component("output_suspension").operation("wake_audio_thread")
        ref.component("native_player").operation("open_output")
        ref.component("webview_ui").operation("schedule_observation")
        ref.component("webview_ui").operation("pause_webview_timers")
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

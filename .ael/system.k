import ael
import ael.impl
import ael.ref

ael.Component("native_player") {
    title = "Native player"
    statement = "Scans the library, selects tracks and plays them through the audio engine."
}

ael.Component("output_suspension") {
    title = "Output suspension"
    statement = "Decides when the audio thread may suspend the output stream and wakes that thread."
}

impl.Bind(ref.component("native_player")) {owns = [impl.glob("src-tauri/src/**"), impl.glob("shell/src/**")]}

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

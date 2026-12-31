import ael.impl
import ael.ref
import ext

ext.PermanentRequirement("FP-AUD-001") {
    title = "Output sample bound"
    statement = "Every sample that reaches the output device is finite and within [-1.0, 1.0]."
    description = """The guard is the outermost step of the audio callback, so it also covers early returns.
It turns NaN into 0.0, turns an infinite or excessive sample into the nearer bound, and leaves every other sample bit for bit."""
}

ext.PermanentRequirement("FP-AUD-002") {
    title = "Limiter and fade"
    statement = "The render step limits both channels together, fades over 10 ms and gives the same output for every buffer length."
    description = """A frame with NaN or an infinity becomes silent in both channels.
The limiter reacts at once and returns to unity gain in one second. At unity gain, samples pass unchanged.
Silence before the first sound does not use up the fade."""
}

ext.PermanentRequirement("FP-AUD-003") {
    title = "Bounded audio callback"
    statement = "The audio callback never waits for the render lock, performs file I/O or writes a log."
    description = "When the lock is taken, the callback outputs silence and counts the miss."
}

ext.PermanentRequirement("FP-AUD-004") {
    title = "Output port facts"
    statement = "The output port reports whether it is running or suspended, its progress, and when a numbered fade has become silent."
    description = """Running out of samples, a changed device and denied realtime priority are ignored.
An invalidated stream stays an error until it is reopened. Any other error clears at the next callback.
Facts that do not fit into the bounded record are counted."""
}

audio_gaps = [impl.Bind(ref.requirement(r)) {
    unverified = [impl.Gap {reason = "The TCK cannot pull audio from an implementation, so it cannot detect a violation."}]
} for r in ["FP-AUD-001", "FP-AUD-002", "FP-AUD-003", "FP-AUD-004"]]

import ael
import ael.ref

ael.Component("current_track_api") {
    runtime = "Windows only"
    title = "Current-track API"
    statement = "Serves the current track to a companion process on the same PC."
    implements = [ref.interface("now_playing")]
    forbids = [ael.Forbid(ref.component("native_player")) {per = [ref.invariant("current_track_read_only")]}]
    satisfies = [ref.requirement("FP-PLAT-004")]
    preserves = [ref.invariant("current_track_read_only"), ref.invariant("current_track_local_only")]
}

ael.Interface("now_playing") {
    mechanism = "api"
    title = "Now playing response"
    statement = "GET /now-playing returns a JSON object that always has version, title, artist and playing."
    description = """spec/schemas/now-playing.schema.json defines the object, and FP-ORCH-017 what its members mean. version is 1."""
    compatibility = "A new member keeps the version. Companion programs refuse every version other than 1."
}

ael.Config(ref.component("current_track_api"), "port") {
    set_at = "boot"
    title = "Listening port"
    statement = "FUNKOT_CURRENT_TRACK_PORT names the port, and an unset, zero or invalid value disables the API."
    description = "The player reads the variable once at startup. There is no fixed application port and no setting in the app."
}

ael.Operation(ref.component("current_track_api"), "answer_request") {
    interface = ref.interface("now_playing")
    title = "Answer a request"
    statement = "Answers GET /now-playing from a loopback host and refuses every other request."
    errors = {
        "400" = "The request is malformed, incomplete, not UTF-8, 8 KiB or larger, or not HTTP/1.1."
        "403" = "The request has an Origin header, or its Host is missing, repeated or not this loopback port."
        "404" = "The path is not /now-playing."
        "405" = "The method is not GET."
    }
    preserves = [ref.invariant("current_track_local_only")]
}

ael.Operation(ref.component("current_track_api"), "start") {
    title = "Start the listener"
    statement = "Starts the listener on 127.0.0.1 when a port is configured."
    errors = {
        unavailable = "An occupied port or a failed thread start logs a warning, and audio playback continues without the API."
    }
    preserves = [ref.invariant("current_track_local_only")]
}

ael.Invariant("current_track_local_only") {
    category = "security"
    title = "Local processes only"
    statement = "Only a native process on the same PC can read the current track."
    description = """The listener binds to 127.0.0.1 and has no LAN binding, CORS support or authentication.
Any local process may read it."""
    scope = [ref.component("current_track_api")]
}

ael.Invariant("current_track_read_only") {
    title = "Read only"
    statement = "The API cannot control playback and exposes no artwork, paths or commands."
    description = "The listener receives only a function that returns the response."
    scope = [ref.component("current_track_api")]
}

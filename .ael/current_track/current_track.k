import ael
import ael.impl
import ael.ref

ael.Component("current_track_api") {
    runtime = "Windows only"
    title = "Current-track API"
    statement = "Serves the current track to a companion process on the same PC."
    implements = [ref.interface("now_playing")]
    forbids = [ael.Forbid(ref.component("native_player")) {per = [ref.invariant("current_track_read_only")]}]
    preserves = [ref.invariant("current_track_read_only"), ref.invariant("current_track_local_only")]
}

impl.Bind(ref.component("current_track_api")) {owns = [impl.glob("src-tauri/src/current_track_http.rs")]}

ael.Interface("now_playing") {
    mechanism = "api"
    title = "Now playing response"
    statement = "GET /now-playing returns a JSON object that always has version, title, artist and playing."
    description = """version is 1.
playing is true only while main playback is actively playing.
A paused or stalled current track keeps its title and artist with playing false.
Before a track is known, and during an audition, title and artist are empty and playing is false.
A track without an embedded title reports its filename. A missing artist is an empty string.
During mixing the current track changes at the end of the transition, not when the incoming audio starts."""
}

impl.Bind(ref.interface("now_playing")) {
    code = [impl.symbol("CurrentTrackSnapshot::from_state")]
    verified_by = [
        impl.symbol("snapshot_has_the_literal_consumer_json_shape", purpose = "Compares the serialized response with a literal JSON string.")
        impl.symbol("snapshot_mapping_handles_pause_stall_audition_and_no_track", purpose = "Checks all fields when playback is paused, stalled, auditioning or has no track.")
    ]
}

ael.Config(ref.component("current_track_api"), "port") {
    set_at = "boot"
    title = "Listening port"
    statement = "FUNKOT_CURRENT_TRACK_PORT names the port, and an unset, zero or invalid value disables the API."
    description = "The player reads the variable once at startup. There is no fixed application port."
}

impl.Bind(ref.component("current_track_api").config("port")) {
    code = [impl.symbol("configured_port_value")]
    verified_by = [impl.symbol("port_configuration_is_opt_in_and_rejects_invalid_values")]
}

ael.Operation(ref.component("current_track_api"), "answer_request") {
    interface = ref.interface("now_playing")
    title = "Answer a request"
    statement = "Answers GET /now-playing from a loopback host and refuses every other request."
    errors = {
        "400" = "The request is malformed, incomplete or too large, or is not HTTP/1.1."
        "403" = "The request has an Origin header, or its Host is missing, repeated or not this loopback port."
        "404" = "The path is not /now-playing."
        "405" = "The method is not GET."
    }
    preserves = [ref.invariant("current_track_local_only")]
}

impl.Bind(ref.component("current_track_api").operation("answer_request")) {
    code = [impl.symbol("classify_request"), impl.symbol("serve_connection")]
    verified_by = [
        impl.symbol("request_filter_allows_only_local_host_get_without_origin", purpose = "Classifies wrong hosts, an Origin header, another method and another path.")
        impl.symbol("listener_serves_json_over_the_documented_route", purpose = "Reads a complete response from a real loopback socket.")
    ]
    unverified = [impl.Gap {reason = "No test sends a malformed, incomplete or oversized request."}]
}

ael.Operation(ref.component("current_track_api"), "start") {
    title = "Start the listener"
    statement = "Starts the listener on 127.0.0.1 when a port is configured."
    errors = {
        unavailable = "An occupied port or a failed thread start logs a warning, and audio playback continues without the API."
    }
    preserves = [ref.invariant("current_track_local_only")]
}

impl.Bind(ref.component("current_track_api").operation("start")) {
    code = [impl.symbol("start")]
    unverified = [impl.Gap {reason = "No test occupies the port and checks that playback continues."}]
}

ael.Invariant("current_track_local_only") {
    category = "security"
    title = "Local processes only"
    statement = "Only a native process on the same PC can read the current track."
    description = """The listener binds to 127.0.0.1 and has no LAN binding, CORS support or authentication.
Any local process may read it."""
    scope = [ref.component("current_track_api")]
}

impl.Bind(ref.invariant("current_track_local_only")) {
    verified_by = [impl.symbol("request_filter_allows_only_local_host_get_without_origin", purpose = "Refuses foreign Host values and browser Origin requests.")]
    unverified = [impl.Gap {reason = "No test checks the address that start binds."}]
}

ael.Invariant("current_track_read_only") {
    title = "Read only"
    statement = "The API cannot control playback and exposes no artwork, paths or commands."
    description = "The module receives a snapshot function and imports no other player code."
    scope = [ref.component("current_track_api")]
}

impl.Bind(ref.invariant("current_track_read_only")) {
    verified_by = [impl.symbol("snapshot_has_the_literal_consumer_json_shape", purpose = "Fails when the response gains a field.")]
}

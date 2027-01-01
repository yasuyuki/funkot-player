import ael.impl
import ael.ref

impl.Bind(ref.component("current_track_api")) {owns = [impl.glob("src-tauri/src/current_track_http.rs"), impl.glob("player-core/src/current_track_api.rs")]}

impl.Bind(ref.requirement("FP-PLAT-004")) {
    verified_by = [
        impl.symbol("test_current_track_requests", file = "tck/conformance.py")
        impl.symbol("test_current_track_port", file = "tck/conformance.py")
        impl.symbol("refusals_follow_the_documented_order")
        impl.symbol("size_and_encoding_are_checked_first")
    ]
}

impl.Bind(ref.interface("now_playing")) {
    code = [impl.symbol("Response::new", file = "player-core/src/current_track_api.rs")]
    verified_by = [
        impl.symbol("response_has_the_literal_consumer_json_shape", purpose = "Compares the serialized response with a literal JSON string.")
        impl.symbol("test_now_playing_projection", file = "tck/conformance.py", purpose = "Checks every response against the schema while playback, pauses and auditions change.")
    ]
}

impl.Bind(ref.component("current_track_api").config("port")) {
    code = [impl.symbol("listen_address"), impl.symbol("configured_address")]
    verified_by = [
        impl.symbol("test_current_track_port", file = "tck/conformance.py")
        impl.symbol("listen_address_is_opt_in_and_always_loopback")
    ]
}

impl.Bind(ref.component("current_track_api").operation("answer_request")) {
    code = [impl.symbol("classify", file = "player-core/src/current_track_api.rs"), impl.symbol("serve_connection")]
    verified_by = [
        impl.symbol("test_current_track_requests", file = "tck/conformance.py", purpose = "Sends malformed, oversized, foreign and wrong requests as bytes.")
        impl.symbol("listener_serves_json_over_the_documented_route", purpose = "Reads a complete response from a real loopback socket.")
        impl.symbol("listener_refuses_requests_with_the_status_of_the_core", purpose = "Reads each refusal from a real loopback socket.")
    ]
}

impl.Bind(ref.component("current_track_api").operation("start")) {
    code = [impl.symbol("start", file = "src-tauri/src/current_track_http.rs")]
    verified_by = [
        impl.symbol("an_occupied_port_disables_the_api_without_stopping_the_caller", purpose = "Occupies a real loopback port and expects an error that returns to the caller.")
    ]
}

impl.Bind(ref.invariant("current_track_local_only")) {
    verified_by = [
        impl.symbol("test_current_track_requests", file = "tck/conformance.py", purpose = "Refuses foreign Host values and browser Origin requests.")
        impl.symbol("listen_address_is_opt_in_and_always_loopback", purpose = "Checks the only address that start can bind.")
    ]
}

impl.Bind(ref.invariant("current_track_read_only")) {
    verified_by = [impl.symbol("response_has_the_literal_consumer_json_shape", purpose = "Fails when the response gains a field.")]
}

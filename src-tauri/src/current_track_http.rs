//! The socket of the current-track API. Its rules are in `funkot_player_core::current_track_api`.
#[cfg(target_os = "windows")]
use std::env;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
#[cfg(any(target_os = "windows", test))]
use std::{
    net::{SocketAddrV4, TcpListener},
    thread,
};

use funkot_player_core::current_track_api::{
    classify, headers_end, Answer, Response, MAX_REQUEST_BYTES,
};
#[cfg(target_os = "windows")]
use funkot_player_core::current_track_api::{listen_address, InvalidPort};

const IO_TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(target_os = "windows")]
pub(crate) fn start(now_playing: fn() -> Response) {
    let Some(addr) = configured_address() else {
        return;
    };
    match listen(addr, now_playing) {
        Ok(()) => log::info!("current-track API listening on http://{addr}/now-playing"),
        Err(err) => log::warn!("current-track API disabled: {err}"),
    }
}

/// Serves on another thread, or returns why the API is unavailable.
#[cfg(any(target_os = "windows", test))]
fn listen(addr: SocketAddrV4, now_playing: fn() -> Response) -> Result<(), String> {
    let listener = TcpListener::bind(addr).map_err(|err| format!("cannot bind {addr}: {err}"))?;
    thread::Builder::new()
        .name("current-track-http".into())
        .spawn(move || serve(listener, addr.port(), now_playing))
        .map_err(|err| format!("cannot start thread: {err}"))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn configured_address() -> Option<SocketAddrV4> {
    let setting = match env::var("FUNKOT_CURRENT_TRACK_PORT") {
        Ok(setting) => Some(setting),
        Err(env::VarError::NotPresent) => None,
        Err(err) => {
            log::warn!("current-track API disabled: cannot read FUNKOT_CURRENT_TRACK_PORT: {err}");
            None
        }
    };
    listen_address(setting.as_deref()).unwrap_or_else(|InvalidPort| {
        log::warn!("current-track API disabled: FUNKOT_CURRENT_TRACK_PORT must be a port number (0 disables it)");
        None
    })
}

#[cfg(any(target_os = "windows", test))]
fn serve(listener: TcpListener, port: u16, now_playing: fn() -> Response) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => serve_connection(stream, port, now_playing),
            Err(err) => log::warn!("current-track API accept failed: {err}"),
        }
    }
}

fn serve_connection(mut stream: TcpStream, port: u16, now_playing: fn() -> Response) {
    if stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .is_err()
        || stream.set_write_timeout(Some(IO_TIMEOUT)).is_err()
    {
        return;
    }
    let answer = classify(&read_request(&mut stream), port);
    let response = if answer == Answer::NowPlaying {
        let body = serde_json::to_vec(&now_playing()).expect("a response always serializes");
        response(answer, "application/json", &body)
    } else {
        let body = answer.reason().to_lowercase() + "\n";
        response(answer, "text/plain; charset=utf-8", body.as_bytes())
    };
    let _ = stream.write_all(&response);
    let _ = stream.flush();
}

/// Returns what arrived until the headers end, the request is too large or time runs out. The
/// core refuses an incomplete or oversized request.
fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let deadline = Instant::now() + IO_TIMEOUT;
    let mut bytes = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    while bytes.len() < MAX_REQUEST_BYTES && !headers_end(&bytes) && Instant::now() < deadline {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    bytes
}

fn response(answer: Answer, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut response = format!("HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", answer.status(), answer.reason(), body.len()).into_bytes();
    response.extend_from_slice(body);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use funkot_player_core::now_playing::{NowPlaying, TrackText};
    use std::net::{Ipv4Addr, Shutdown};

    fn example_response() -> Response {
        let now = NowPlaying {
            track: Some("/music/a.wav".into()),
            playing: true,
        };
        let tags = TrackText {
            title: Some("曲".into()),
            artist: None,
        };
        Response::new(&now, &tags)
    }

    /// Sends the request in two parts through a real loopback socket.
    fn exchange(request: impl Fn(u16) -> (String, String)) -> String {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let join = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve_connection(stream, port, example_response);
        });
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (first, rest) = request(port);
        client.write_all(first.as_bytes()).unwrap();
        client.write_all(rest.as_bytes()).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        join.join().unwrap();
        response
    }

    #[test]
    fn listener_serves_json_over_the_documented_route() {
        let response = exchange(|port| {
            let host = format!("Host: 127.0.0.1:{port}\r\n\r\n");
            ("GET /now-playing HTTP/1.1\r\n".into(), host)
        });
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(response.contains("Content-Type: application/json\r\n"));
        assert!(response.contains("Cache-Control: no-store\r\n"));
        assert!(
            response.ends_with("{\"version\":1,\"title\":\"曲\",\"artist\":\"\",\"playing\":true}")
        );
    }

    #[test]
    fn an_occupied_port_disables_the_api_without_stopping_the_caller() {
        let occupant = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = occupant.local_addr().unwrap().port();
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let (done, result) = std::sync::mpsc::channel();
        thread::spawn(move || done.send(listen(addr, example_response)));
        let error = result
            .recv_timeout(Duration::from_secs(10))
            .expect("listen returns without waiting for the port")
            .unwrap_err();
        assert!(
            error.starts_with(&format!("cannot bind {addr}: ")),
            "{error}"
        );

        // The occupant still owns the port, so no API thread took it over.
        let client = TcpStream::connect(addr).unwrap();
        let (_, peer) = occupant.accept().unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
    }

    #[test]
    fn listener_refuses_requests_with_the_status_of_the_core() {
        for (request, status) in [
            (
                "GET /now-playing HTTP/1.1\r\nHost: 127.0.0.1",
                "400 Bad Request",
            ),
            ("GET /now-playing HTTP/1.1\r\n\r\n", "403 Forbidden"),
        ] {
            let response = exchange(|_| (request.into(), String::new()));
            assert!(response.starts_with(&format!("HTTP/1.1 {status}\r\n")));
        }
        for (method, path, status) in [
            ("GET", "/other", "404 Not Found"),
            ("POST", "/now-playing", "405 Method Not Allowed"),
        ] {
            let response = exchange(|port| {
                let host = format!("Host: localhost:{port}\r\n\r\n");
                (format!("{method} {path} HTTP/1.1\r\n"), host)
            });
            assert!(response.starts_with(&format!("HTTP/1.1 {status}\r\n")));
        }
    }
}

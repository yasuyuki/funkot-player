//! The rules of the current-track API. The host owns the socket, its timeouts and the thread.
use crate::now_playing::{display_metadata, NowPlaying, TrackText};
use serde::Serialize;
use std::net::{Ipv4Addr, SocketAddrV4};

/// A request of this size or more is refused.
pub const MAX_REQUEST_BYTES: usize = 8 * 1024;

/// The body of a successful answer. Its members are a contract with other programs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Response {
    version: u8,
    title: String,
    artist: String,
    playing: bool,
}

impl Response {
    /// `tags` are those of `now.track`, and are ignored without one.
    pub fn new(now: &NowPlaying, tags: &TrackText) -> Self {
        let (title, artist) = now
            .track
            .as_deref()
            .map(|path| display_metadata(path, tags))
            .unwrap_or_default();
        Self {
            version: 1,
            title,
            artist,
            playing: now.playing,
        }
    }
}

/// Where the setting tells the API to listen: always loopback, and nowhere without a port.
pub fn listen_address(setting: Option<&str>) -> Result<Option<SocketAddrV4>, InvalidPort> {
    let port = match setting {
        Some(text) => text.parse::<u16>().map_err(|_| InvalidPort)?,
        None => 0,
    };
    Ok((port != 0).then(|| SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidPort;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    NowPlaying,
    Malformed,
    Forbidden,
    NotFound,
    MethodNotAllowed,
}

impl Answer {
    pub fn status(self) -> u16 {
        match self {
            Self::NowPlaying => 200,
            Self::Malformed => 400,
            Self::Forbidden => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
        }
    }
    pub fn reason(self) -> &'static str {
        match self {
            Self::NowPlaying => "OK",
            Self::Malformed => "Bad Request",
            Self::Forbidden => "Forbidden",
            Self::NotFound => "Not Found",
            Self::MethodNotAllowed => "Method Not Allowed",
        }
    }
}

/// Whether the blank line that ends the headers has arrived.
pub fn headers_end(request: &[u8]) -> bool {
    request.windows(4).any(|window| window == b"\r\n\r\n")
}

/// Decides the answer to the bytes that arrived on `port`. A request from a browser page or for
/// another host is refused before its method and path are looked at.
pub fn classify(request: &[u8], port: u16) -> Answer {
    if request.len() >= MAX_REQUEST_BYTES || !headers_end(request) {
        return Answer::Malformed;
    }
    let Ok(request) = std::str::from_utf8(request) else {
        return Answer::Malformed;
    };
    let mut lines = request.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(path), Some("HTTP/1.1"), None) = (
        request_line.next(),
        request_line.next(),
        request_line.next(),
        request_line.next(),
    ) else {
        return Answer::Malformed;
    };
    let mut host = None;
    for line in lines.take_while(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            return Answer::Malformed;
        };
        if name.eq_ignore_ascii_case("origin") {
            return Answer::Forbidden;
        }
        if name.eq_ignore_ascii_case("host") && host.replace(value.trim()).is_some() {
            return Answer::Forbidden;
        }
    }
    if !host.is_some_and(|host| is_own_host(host, port)) {
        return Answer::Forbidden;
    }
    if method != "GET" {
        return Answer::MethodNotAllowed;
    }
    if path != "/now-playing" {
        return Answer::NotFound;
    }
    Answer::NowPlaying
}

fn is_own_host(host: &str, port: u16) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, given)) if given == port.to_string() => name,
        // HTTP clients omit the default port.
        None if port == 80 => host,
        _ => return false,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_has_the_literal_consumer_json_shape() {
        let tags = TrackText {
            title: Some("曲\"名".into()),
            artist: Some("Artist".into()),
        };
        let now = NowPlaying {
            track: Some("/music/a.wav".into()),
            playing: true,
        };
        let json = |now, tags| serde_json::to_string(&Response::new(now, tags)).unwrap();
        assert_eq!(
            json(&now, &tags),
            r#"{"version":1,"title":"曲\"名","artist":"Artist","playing":true}"#
        );
        assert_eq!(
            json(&NowPlaying::default(), &tags),
            r#"{"version":1,"title":"","artist":"","playing":false}"#
        );
    }

    #[test]
    fn listen_address_is_opt_in_and_always_loopback() {
        for disabled in [None, Some("0")] {
            assert_eq!(listen_address(disabled), Ok(None));
        }
        let address = listen_address(Some("43123")).unwrap().unwrap();
        assert_eq!(address.to_string(), "127.0.0.1:43123");
        for invalid in ["", "-1", "65536", " 1", "not-a-port"] {
            assert_eq!(listen_address(Some(invalid)), Err(InvalidPort));
        }
    }

    #[test]
    fn refusals_follow_the_documented_order() {
        let classify = |text: &str| classify(text.as_bytes(), 43123).status();
        let ours = "Host: localhost:43123\r\n";
        for (request_line, headers, status) in [
            ("GET /now-playing HTTP/1.1", ours, 200),
            (
                "GET /now-playing HTTP/1.1",
                "HOST: 127.0.0.1:43123\r\n",
                200,
            ),
            ("GET /now-playing HTTP/1.0", ours, 400),
            ("GET  /now-playing HTTP/1.1", ours, 400),
            ("GET /now-playing HTTP/1.1", "no colon\r\n", 400),
            ("GET /now-playing HTTP/1.1", "", 403),
            ("GET /now-playing HTTP/1.1", "Host: 127.0.0.1\r\n", 403),
            (
                "GET /now-playing HTTP/1.1",
                "Host: evil.test:43123\r\n",
                403,
            ),
            ("POST /other HTTP/1.1", "Host: localhost:1\r\n", 403),
            ("POST /other HTTP/1.1", ours, 405),
            ("GET /other HTTP/1.1", ours, 404),
        ] {
            let request = format!("{request_line}\r\n{headers}\r\n");
            assert_eq!(classify(&request), status, "{request:?}");
        }
        let request = format!("GET /now-playing HTTP/1.1\r\n{ours}");
        assert_eq!(classify(&format!("{request}{ours}\r\n")), 403);
        assert_eq!(classify(&format!("{request}Origin: null\r\n\r\n")), 403);
        assert_eq!(classify(&request), 400);
    }

    #[test]
    fn the_default_port_may_be_omitted_from_host() {
        let request = b"GET /now-playing HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(classify(request, 80), Answer::NowPlaying);
    }

    #[test]
    fn size_and_encoding_are_checked_first() {
        let request = |padding: usize| {
            let text = "GET /now-playing HTTP/1.1\r\nHost: localhost:1\r\nX: ";
            [
                text.as_bytes(),
                &vec![b'a'; padding - text.len() - 4],
                b"\r\n\r\n",
            ]
            .concat()
        };
        let mut largest = request(MAX_REQUEST_BYTES - 1);
        assert_eq!(classify(&largest, 1), Answer::NowPlaying);
        assert_eq!(classify(&request(MAX_REQUEST_BYTES), 1), Answer::Malformed);
        largest[60] = 0xff;
        assert_eq!(classify(&largest, 1), Answer::Malformed);
    }
}

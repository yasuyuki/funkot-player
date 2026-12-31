use funkot_player_core::wire::{
    HandshakeResponse, Operation, Request, ShutdownResponse, SPEC_EDITION, WIRE_VERSION,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let frame: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
        let id = frame["id"].as_str().unwrap_or_default();
        let operation = match Request::deserialize(&frame) {
            Ok(Request::Req(op)) if !id.is_empty() => Some(op),
            _ => None,
        };
        let shutdown = matches!(operation, Some(Operation::Shutdown(_)));
        match operation {
            Some(Operation::Handshake(req)) if req.wire_version == WIRE_VERSION => {
                serde_json::to_writer(
                    &mut output,
                    &HandshakeResponse {
                        id: req.id,
                        ok: true,
                        wire_version: WIRE_VERSION,
                        spec_edition: SPEC_EDITION,
                        sut_name: env!("CARGO_BIN_NAME"),
                        capabilities: &["handshake"],
                    },
                )?;
            }
            Some(Operation::Handshake(req)) => {
                serde_json::to_writer(
                    &mut output,
                    &json!({
                        "type": "res", "id": req.id, "ok": false, "wire_version": WIRE_VERSION,
                        "error": {"code": "unsupported_wire_version", "message": "supported wire_version is 1"}
                    }),
                )?;
            }
            Some(Operation::Shutdown(req)) => {
                serde_json::to_writer(
                    &mut output,
                    &ShutdownResponse {
                        id: req.id,
                        ok: true,
                    },
                )?;
            }
            None => {
                serde_json::to_writer(
                    &mut output,
                    &json!({
                        "type": "res", "id": id, "ok": false,
                        "error": {"code": "invalid_request", "message": "expected a handshake or shutdown request"}
                    }),
                )?;
            }
        }
        output.write_all(b"\n")?;
        output.flush()?;
        if shutdown {
            return Ok(());
        }
    }
}

fn main() -> io::Result<()> {
    serve(io::stdin().lock(), io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_do_not_terminate_the_stream_and_shutdown_stops_it() {
        let input = r#"bad json
{"type":"req","id":"u","op":"unknown"}
{"type":"res","id":"r","op":"shutdown"}
{"type":"req","id":"","op":"shutdown"}
{"type":"req","id":"extra","op":"shutdown","wire_version":1}
{"type":"req","id":"v","op":"handshake","wire_version":2}
{"type":"req","id":"接続","op":"handshake","wire_version":1}
{"type":"req","id":"s","op":"shutdown"}
{"type":"req","id":"ignored","op":"shutdown"}
"#;
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = output
            .as_slice()
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(replies.len(), 8);
        for (reply, id) in replies.iter().zip(["", "u", "r", "", "extra"]) {
            assert_eq!(reply["id"], id);
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["error"]["code"], "invalid_request");
        }
        assert_eq!(
            replies[5],
            json!({
                "type":"res","id":"v","ok":false,"wire_version":1,
                "error":{"code":"unsupported_wire_version","message":"supported wire_version is 1"}
            })
        );
        assert_eq!(
            replies[6],
            json!({
                "type":"res","id":"接続","ok":true,"wire_version":1,"spec_edition":"1.0.0",
                "sut_name":"funkot-player-tck-sut","capabilities":["handshake"]
            })
        );
        assert_eq!(replies[7], json!({"type":"res","id":"s","ok":true}));
    }
}

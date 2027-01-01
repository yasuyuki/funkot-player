use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

fn exercise(commands: &[Value]) -> Vec<Value> {
    let mut sut = Command::new(env!("CARGO_BIN_EXE_funkot-player-tck-sut"))
        .env_remove("FUNKOT_TCK_WORKDIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(sut.stdout.take().unwrap()).lines();
    let mut replies = Vec::new();
    for (i, command) in commands.iter().enumerate() {
        let req = json!({"type":"req","id":i.to_string(),"op":"control","run_id":"wire","command":command});
        writeln!(sut.stdin.as_mut().unwrap(), "{req}").unwrap();
        let mut read = || serde_json::from_str::<Value>(&output.next().unwrap().unwrap()).unwrap();
        let trace = read();
        assert_eq!(trace["ev"], "trace", "{trace}");
        let reply = read();
        assert_eq!(reply["outcome"], "accepted", "{command}: {reply}");
        assert_eq!(trace["data"]["seq"], i + 1);
        assert_eq!(trace["data"]["data"]["snapshot"], reply["snapshot"]);
        assert_eq!(trace["data"]["data"]["dropped"], reply["dropped"]);
        replies.push(reply);
    }
    drop(sut.stdin.take());
    assert!(sut.wait().unwrap().success());
    replies
}

fn transport(action: &str) -> Value {
    json!({"kind":"transport","action":action,"origin":"app"})
}
fn event(event: &str) -> Value {
    json!({"kind":"engine_event","event":event})
}
fn pull() -> Value {
    json!({"kind":"audio_pull","frames":640})
}

#[test]
fn main_transition_survives_audition_and_replay_until_completion() {
    let steps = exercise(&[
        transport("start"),
        pull(),
        event("transition"),
        transport("audition"),
        pull(),
        event("transition"),
        event("transition_ended"),
        transport("audition_again"),
        transport("resume_autodj"),
        event("transition_ended"),
        event("ended"),
        transport("play"),
        pull(),
    ]);
    let s = |i: usize| &steps[i]["snapshot"];
    let pair = json!(["0-0", "0-1"]);
    assert_eq!(s(2)["in_progress"], pair);
    assert!(s(3)["in_progress"].is_null());
    assert_eq!(s(5)["in_progress"], json!(["audition-0", "audition-1"]));
    assert_eq!(s(6)["now"], "audition-1");
    assert_eq!(s(7)["parked_in_progress"], pair);
    assert_eq!(s(8)["in_progress"], pair);
    assert_eq!(s(8)["plays"], 1);
    assert_eq!(s(9)["now"], "0-1");
    assert!(s(9)["in_progress"].is_null());
    assert_eq!(s(9)["plays"], 2);
    assert_eq!(s(10)["intent"], "ended");
    assert_eq!(s(10)["finished"], true);
    assert_eq!(s(11)["finished"], false);
    assert_eq!(s(11)["phase"], "paused");
    assert_eq!(s(12)["phase"], "playing");
    assert!(steps.iter().all(|step| step["dropped"] == 0));
}

#[test]
fn reopening_requires_a_successful_pull_and_contention_freezes_both_engines() {
    let miss = |enabled: bool| json!({"kind":"fault","port":"render_lock_miss","enabled":enabled});
    let steps = exercise(&[
        transport("start"),
        json!({"kind":"audio_error","error":"stream_invalidated"}),
        json!({"kind":"advance","ms":1000}),
        json!({"kind":"advance","ms":2000}),
        miss(true),
        pull(),
        miss(false),
        pull(),
        transport("audition"),
        miss(true),
        pull(),
    ]);
    let s = |i: usize| &steps[i]["snapshot"];
    assert_eq!(s(2)["output"], "reopening");
    assert_eq!(s(3)["output"], "reopening");
    assert_eq!(s(3)["phase"], "starting");
    assert_eq!(s(5)["phase"], "starting");
    assert_eq!(s(5)["main_frames"], 0);
    assert_eq!(s(5)["main_polls"], 0);
    assert_eq!(s(5)["silent"], true);
    assert_eq!(s(7)["phase"], "playing");
    assert_eq!(s(7)["silent"], false);
    assert_eq!(s(10)["render_lock_misses"], 2);
    assert_eq!(s(10)["render_lock_missed_frames"], 1280);
    assert_eq!(s(10)["main_frames"], 640);
    assert_eq!(s(10)["audition_frames"], 0);
    assert_eq!(s(10)["silent"], true);
}

#[test]
fn audition_uses_the_same_bounded_event_delivery_as_main() {
    let steps = exercise(&[
        transport("start"),
        pull(),
        transport("audition"),
        json!({"kind":"fault","port":"overflow","enabled":true}),
        pull(),
        event("transition"),
        event("transition_ended"),
    ]);
    for (i, step) in steps[4..].iter().enumerate() {
        assert_eq!(step["dropped"], i + 1);
        assert_eq!(step["snapshot"]["plays"], 1);
        assert_eq!(
            step["snapshot"]["now"],
            if i == 2 { "audition-1" } else { "audition-0" }
        );
        assert_eq!(step["snapshot"]["in_progress"].is_null(), i != 1);
    }
}

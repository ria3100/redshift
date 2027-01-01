// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What one side makes of what only a later version, or an earlier one, says.

use std::io::Write as _;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use redshift_os::local::UnixStream;
use redshift_protocol::contract::Action;
use redshift_protocol::link::{Heard, Link, Readable, Sent};
use redshift_protocol::message::{FromScreen, Part, Question, Shown, ToScreen};
use serde::Serialize;

const PATIENCE: Duration = Duration::from_secs(10);
const MAIN: u8 = 0;
const SHELL: u8 = 1;

/// What is heard of envelopes in these lanes.
#[expect(clippy::unwrap_used, reason = "only tests send them")]
fn heard<R>(all: &[(u8, &str)]) -> Vec<Heard<R>>
where
    R: Readable + Sent<Answer: Serialize + Sent + Send> + Send + 'static,
{
    let (one, other) = UnixStream::pair().unwrap();
    let (tell, told): (_, Receiver<Heard<R>>) = channel();
    let limits = (1 << 20, 1 << 20);
    let link = Link::<R::Answer>::new(
        &one,
        limits,
        None,
        |_| true,
        move |what| drop(tell.send(what)),
    );
    let _link = link.unwrap();
    for (lane, json) in all {
        let length = u16::try_from(json.len()).unwrap().to_be_bytes();
        let head = [*lane, 0, length[0], length[1]];
        (&other)
            .write_all(&[&head, json.as_bytes()].concat())
            .unwrap();
    }
    drop(other);
    let mut said = Vec::new();
    loop {
        match told.recv_timeout(PATIENCE).unwrap() {
            Heard::Closed => return said,
            what => said.push(what),
        }
    }
}

const PONG: (u8, &str) = (MAIN, r#"{"type":"pong"}"#);

fn from_host(lane: u8, json: &str) -> Vec<Heard<ToScreen<Shown>>> {
    let mut all = heard(&[(lane, json), PONG]);
    let last = all.pop();
    assert!(
        matches!(last, Some(Heard::Message(ToScreen::Pong))),
        "{json}"
    );
    all
}

#[test]
fn an_unknown_message_is_left_out_and_nothing_is_sent_again() {
    // That it came at all says that the main thread there goes on.
    let all = from_host(MAIN, r#"{"type":"celebrate","how":{"type":"loudly"}}"#);
    assert!(matches!(all[..], [Heard::Part]));
    for json in [
        r#"{"type":"shell","shell":"s","what":{"type":"sing"}}"#,
        r#"{"type":"shell","shell":"s","what":{"type":"display","number":1,"what":{"type":"smell"}}}"#,
        r#"{"what":{"type":"input","outcome":{"type":"dropped","loss":"new"}},"shell":"s","type":"shell"}"#,
    ] {
        assert!(from_host(SHELL, json).is_empty(), "{json}");
    }
}

#[test]
fn an_unknown_question_is_one_to_cancel() {
    let json = r#"{"type":"ask","id":"q","question":{"type":"draw","canvas":[1]}}"#;
    let all = from_host(MAIN, json);
    let [Heard::Message(ToScreen::Ask { id, question })] = &all[..] else {
        panic!("{} heard", all.len());
    };
    assert_eq!((&**id, question), ("q", &Question::Unknown));
}

#[test]
fn an_unknown_part_is_left_out_of_an_update() {
    let json = r#"{"type":"show","number":7,"snapshots":[{"type":"map","body":{"a":1}},{"type":"chat","body":{"b":2}}],"why":1}"#;
    let all = from_host(MAIN, json);
    let [
        Heard::Message(ToScreen::Show {
            number: 7,
            snapshots,
        }),
    ] = &all[..]
    else {
        panic!("{} heard", all.len());
    };
    let parts: Vec<_> = snapshots.iter().map(|shown| shown.part).collect();
    assert_eq!(parts, [Part::Unknown, Part::Chat]);
}

#[test]
fn an_unknown_action_is_known_to_be_one() {
    let sent = r#"{"id":"r","after":[]}"#;
    let act = format!(
        r#"{{"type":"act","number":3,"action":{{"type":"dance","to":"a"}},"sent":{sent}}}"#
    );
    let all = heard::<FromScreen>(&[(MAIN, &act), (MAIN, r#"{"type":"bow"}"#)]);
    let [
        Heard::Message(FromScreen::Act {
            number: 3,
            action,
            sent,
        }),
        Heard::Part,
    ] = &all[..]
    else {
        panic!("{all:?}");
    };
    assert_eq!(**action, Action::Unknown);
    assert!(sent.is_some());
    assert!(action.sends().is_none(), "its text stays with the screen");
}

#[test]
fn what_is_broken_is_no_unknown() {
    for json in [
        r#"{"type":"pong""#,
        r#"{"type":"greet"}"#,
        r#"{"type":"ask","id":"q","question":{"type":"time"}}"#,
        r#"{"type":"ticket","ticket":"unknown variant"#,
        r#"{"type":"ticket","ticket":["unknown variant"]}"#,
    ] {
        assert!(
            matches!(from_host(MAIN, json)[..], [Heard::Unreadable]),
            "{json}"
        );
    }
}

/// Before messages had their `type` in them, builds were not released, but one may still run.
#[test]
fn the_first_words_of_an_earlier_build_are_unreadable() {
    let all = heard::<ToScreen<Shown>>(&[(MAIN, r#"{"greet":{"key":"k"}}"#)]);
    assert!(matches!(all[..], [Heard::Unreadable]));
    let hello = r#"{"hello":{"protocol":1,"version":"0.1.0","language":"en","key":"k"}}"#;
    for json in [hello, r#""bye""#] {
        assert_eq!(heard::<FromScreen>(&[(MAIN, json)]), [Heard::Unreadable]);
    }
}

#[test]
fn an_unknown_lane_ends_the_connection() {
    let all = heard::<ToScreen<Shown>>(&[PONG, (7, r#"{"type":"pong"}"#), PONG]);
    assert!(matches!(all[..], [Heard::Message(ToScreen::Pong)]));
}

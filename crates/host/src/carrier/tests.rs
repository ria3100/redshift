// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, Sender};

use super::testing::{Asked, EVENTS, reply, serve};
use super::*;

const LONG: Duration = Duration::from_secs(20);

/// A process that ends with its input, and what is heard of it.
struct Carried {
    child: Child,
    password: String,
    said: Receiver<Said>,
    /// What it writes; its output ends with this.
    output: Option<Sender<String>>,
}

fn carried(first: &str, silence: Duration) -> Carried {
    let server = Server {
        user: "me",
        password: "A_PASSWORD",
        events: "/events",
    };
    let mut command = Command::new("/bin/cat");
    let mut carrier = Carrier::new(Some(server), &mut command);
    carrier.silence = silence;
    let mut all = command.get_envs();
    let (name, password) = all.next().expect("it is told the password");
    assert_eq!(name, "A_PASSWORD");
    let password = password.unwrap().to_str().unwrap().to_owned();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let (output, lines) = channel();
    let (send, said) = channel();
    output.send("a warning".into()).unwrap();
    output.send(first.into()).unwrap();
    spawn(move || {
        carrier.carry(stdin, lines.into_iter(), move |said| {
            let _ = send.send(said);
        });
    });
    Carried {
        child,
        password,
        said,
        output: Some(output),
    }
}

impl Carried {
    fn line(&self) -> String {
        match self.said.recv_timeout(LONG) {
            Ok(Said::Line(line)) => line,
            Ok(Said::Ready(_)) => panic!("it is ready"),
            Ok(Said::Lost(reason)) => panic!("it is lost: {reason}"),
            Err(error) => panic!("{error}"),
        }
    }

    fn input(&self) -> Input {
        match self.said.recv_timeout(LONG) {
            Ok(Said::Ready(input)) => input,
            Ok(Said::Line(line)) => panic!("{line}"),
            Ok(Said::Lost(reason)) => panic!("it is lost: {reason}"),
            Err(error) => panic!("{error}"),
        }
    }

    fn reason(&self) -> String {
        let lost = self.said.iter().find_map(|said| match said {
            Said::Lost(reason) => Some(reason),
            _ => None,
        });
        lost.expect("it is lost")
    }
}

/// Says what it was asked, without an end of its events.
fn echo(asked: &Asked, mut stream: TcpStream) {
    match &*asked.what {
        "get /events" => {
            stream.write_all(EVENTS.as_bytes()).unwrap();
            // In pieces that end within an event and within a character.
            let event = ": alive\n\ndata: {\"type\":\"é\"}\n\n".as_bytes();
            for piece in [&event[..25], &event[25..]] {
                write!(stream, "{:x}\r\n", piece.len()).unwrap();
                stream.write_all(piece).unwrap();
                stream.write_all(b"\r\n").unwrap();
                stream.flush().unwrap();
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(LONG);
        }
        "get /odd" => reply(stream, 404, "not JSON"),
        "get /none" => reply(stream, 204, ""),
        "get /away" => {
            let _ = stream.write_all(
                b"HTTP/1.1 302 X\r\nLocation: http://localhost:1/\r\nContent-Length: 0\r\n\r\n",
            );
        }
        // It breaks off.
        "get /dead" => {}
        what => {
            let body = json!({ "what": what, "body": asked.body });
            reply(stream, 200, &body.to_string());
        }
    }
}

#[test]
fn events_and_answers_arrive_and_the_server_ends_with_the_input() {
    let (heads, seen) = channel();
    let first = serve(move |asked, stream| {
        let _ = heads.send(asked.head.clone());
        echo(asked, stream);
    });
    let mut carried = carried(&first, LONG);
    let mut input = carried.input();
    assert_eq!(carried.line(), r#"{"event": {"type":"server.connected"}}"#);
    assert_eq!(carried.line(), r#"{"event": {"type":"é"}}"#);
    let mut ask = |method: &str, path: &str, body: &str| {
        let asked = format!(r#"{{"id":7,"method":"{method}","path":"{path}","body":{body}}}"#);
        input.say(&asked).unwrap();
        let answer: serde_json::Value = serde_json::from_str(&carried.line()).unwrap();
        assert_eq!(answer["id"], 7);
        (answer["status"].as_u64().unwrap(), answer["body"].clone())
    };
    for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        let what = format!("{} /a?b=%20", method.to_lowercase());
        let said = json!({ "what": what, "body": "" });
        assert_eq!(ask(method, "/a?b=%20", "null"), (200, said));
    }
    let said = json!({ "what": "post /a", "body": r#"{"b":["\"é"]}"# });
    assert_eq!(ask("POST", "/a", r#"{"b":["\"é"]}"#), (200, said));
    assert_eq!(ask("GET", "/odd", "null"), (404, json!(null)));
    assert_eq!(ask("GET", "/none", "null"), (204, json!(null)));
    assert_eq!(ask("GET", "/away", "null"), (302, json!(null)));
    let (status, body) = ask("GET", "/dead", "null");
    assert_eq!(status, 504);
    assert!(body["message"].is_string());
    let user = BASE64_STANDARD.encode(format!("me:{}", carried.password));
    let expected = format!("authorization: basic {}", user.to_lowercase());
    let heads: Vec<String> = seen.try_iter().collect();
    assert_eq!(heads.len(), 11);
    assert!(heads.iter().all(|head| head.contains(&expected)));
    assert!(carried.child.try_wait().unwrap().is_none());
    drop(input);
    assert!(carried.child.wait().unwrap().success());
}

#[test]
fn a_server_that_cannot_be_heard_is_lost() {
    let refuses = serve(|_, stream| reply(stream, 401, "{}"));
    let breaks = serve(|_, mut stream| stream.write_all(EVENTS.as_bytes()).unwrap());
    let elsewhere = r#"{"url":"http://127.0.0.1.example.com:80"}"#;
    for (first, reason) in [
        (&*refuses, "401"),
        (&breaks, ""),
        (elsewhere, "not on this"),
    ] {
        let mut carried = carried(first, LONG);
        let said = carried.reason();
        assert!(said.contains(reason), "{said}");
        // Nobody has its input any more.
        assert!(carried.child.wait().unwrap().success());
    }
}

#[test]
fn a_server_that_falls_silent_is_lost() {
    let first = serve(echo);
    let carried = carried(&first, Duration::from_millis(500));
    let _input = carried.input();
    assert_ne!(carried.reason(), "");
}

#[test]
fn a_server_that_ended_is_not_lost() {
    let first = serve(|_, mut stream| stream.write_all(EVENTS.as_bytes()).unwrap());
    let mut carried = carried(&first, LONG);
    drop(carried.output.take());
    let lost = |said| matches!(said, Said::Lost(_));
    assert!(!carried.said.iter().any(lost));
}

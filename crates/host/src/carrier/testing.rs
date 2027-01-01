// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A small HTTP server within a test.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};

use crate::work::spawn;

/// What it was asked: the method with the path, all lines of the head, and the body.
pub(crate) struct Asked {
    pub(crate) what: String,
    pub(crate) head: String,
    pub(crate) body: String,
}

/// The start of an answer whose body comes in chunks, with the first event.
pub(crate) const EVENTS: &str = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
    20\r\ndata: {\"type\":\"server.connected\"\r\n3\r\n}\n\n\r\n";

/// Gives each request to `answer`, on a thread of its own. Returns what a program says that has
/// this server.
pub(crate) fn serve(answer: impl Fn(&Asked, TcpStream) + Clone + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let answer = answer.clone();
            spawn(move || {
                if let Some((asked, stream)) = asked(stream) {
                    answer(&asked, stream);
                }
            });
        }
    });
    format!(r#"{{"url":"http://127.0.0.1:{port}"}}"#)
}

fn asked(stream: TcpStream) -> Option<(Asked, TcpStream)> {
    let mut from = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if from.read_line(&mut head).ok()? == 0 {
            return None;
        }
    }
    let head = head.to_lowercase();
    let body = if head.contains("transfer-encoding: chunked") {
        chunks(&mut from)?
    } else {
        let length = head.split_once("content-length: ").map_or(0, |(_, rest)| {
            rest.lines().next().unwrap().parse::<usize>().unwrap()
        });
        let mut body = vec![0; length];
        from.read_exact(&mut body).ok()?;
        body
    };
    let mut words = head.split(' ');
    let asked = Asked {
        what: format!("{} {}", words.next()?, words.next()?),
        body: String::from_utf8(body).ok()?,
        head,
    };
    Some((asked, from.into_inner()))
}

/// A body in chunks, up to the empty line after the last one. Closing with some of it unread would
/// break the connection before the answer arrives.
fn chunks(from: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        from.read_line(&mut line).ok()?;
        let size = usize::from_str_radix(line.trim_end(), 16).ok()?;
        if size == 0 {
            break;
        }
        let mut chunk = vec![0; size + 2];
        from.read_exact(&mut chunk).ok()?;
        body.extend_from_slice(&chunk[..size]);
    }
    let mut line = String::new();
    while line != "\r\n" {
        line.clear();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
    }
    Some(body)
}

pub(crate) fn reply(mut to: TcpStream, status: u16, body: &str) {
    let length = body.len();
    let _ = write!(
        to,
        "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\n\r\n{body}"
    );
}

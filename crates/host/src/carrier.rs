// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Carries what a connection and its process say to each other: a line each through the process's
//! input and output, or over HTTP if the process is a [`Server`]. The connection gets and gives the
//! same kind of messages either way.

use std::convert::Infallible;
use std::io::{BufRead as _, BufReader, Error, ErrorKind, Result, Write as _};
use std::process::{ChildStdin, Command};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use redshift_agent::Server;
use redshift_core::id::new_id;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;
use serde_json::value::RawValue;
use ureq::http::{Request, header};

use crate::work::spawn;

/// A request that takes longer gets no answer.
const ANSWER: Duration = Duration::from_mins(1);
/// A server that says nothing for longer is gone. It gives a sign of life every 15 s.
const SILENCE: Duration = Duration::from_mins(1);
/// Between the end of a server and that of its events, whichever comes first.
const GRACE: Duration = Duration::from_secs(2);
const NO_ANSWER: u16 = 504;

/// What the connection hears.
pub(crate) enum Said {
    /// From now on the process can be told something.
    Ready(Input),
    Line(String),
    /// The process runs, but does not say anything any more, for this reason.
    Lost(String),
}

/// Takes what the process is told. Dropping it closes the process's input.
pub(crate) enum Input {
    Lines(ChildStdin),
    Requests {
        site: Site,
        answer: Box<dyn Fn(String) + Send>,
        /// The server ends with it.
        _open: ChildStdin,
    },
}

impl Input {
    /// Fails once the process is gone.
    pub(crate) fn say(&mut self, message: &str) -> Result<()> {
        match self {
            Self::Lines(stdin) => writeln!(stdin, "{message}").and_then(|()| stdin.flush()),
            Self::Requests { site, answer, .. } => {
                let asked: Asked<'_> = serde_json::from_str(message)?;
                answer(site.ask(&asked));
                Ok(())
            }
        }
    }
}

/// The way to one process.
pub(crate) struct Carrier {
    server: Option<(Server, String)>,
    silence: Duration,
}

impl Carrier {
    /// `command` starts the process. A server gets a password of its own, which nobody else is told.
    pub(crate) fn new(server: Option<Server>, command: &mut Command) -> Self {
        let server = server.map(|server| {
            let password = new_id();
            command.env(server.password, &password);
            (server, password)
        });
        Self {
            server,
            silence: SILENCE,
        }
    }

    /// Returns once `lines`, which the process writes, are at their end.
    pub(crate) fn carry(
        self,
        stdin: ChildStdin,
        mut lines: impl Iterator<Item = String>,
        hear: impl Fn(Said) + Clone + Send + 'static,
    ) {
        let Some((server, password)) = self.server else {
            hear(Said::Ready(Input::Lines(stdin)));
            lines.for_each(|line| hear(Said::Line(line)));
            return;
        };
        let Some(address) = lines.find_map(|line| address(&line)) else {
            return;
        };
        let site = address.map(|address| Site::new(address, &server, &password));
        let (runs, ran) = channel::<Infallible>();
        let (listens, listened) = channel::<Infallible>();
        spawn(move || {
            let reason = match site {
                Ok(site) => site.listen(server.events, self.silence, stdin, &hear),
                Err(error) => error,
            };
            drop(listens);
            if ran.recv_timeout(GRACE) == Err(RecvTimeoutError::Timeout) {
                hear(Said::Lost(reason.to_string()));
            }
        });
        // Read to their end, so that writing more does not stop the process.
        lines.for_each(drop);
        drop(runs);
        // What it said last may still be on its way.
        let _ = listened.recv_timeout(GRACE);
    }
}

/// What a server says of itself, if `line` does that. Nothing but this Mac is talked to.
fn address(line: &str) -> Option<Result<String>> {
    #[derive(Deserialize)]
    struct Told {
        url: String,
    }
    let Told { url } = serde_json::from_str(line).ok()?;
    let port = url.strip_prefix("http://127.0.0.1:");
    let port = port.and_then(|port| port.trim_end_matches('/').parse::<u16>().ok());
    Some(
        port.map(|port| format!("http://127.0.0.1:{port}"))
            .ok_or_else(|| Error::new(ErrorKind::InvalidData, "its address is not on this Mac")),
    )
}

#[derive(Deserialize)]
struct Asked<'a> {
    id: u64,
    method: &'a str,
    path: String,
    #[serde(borrow)]
    body: Option<&'a RawValue>,
}

/// A server that runs.
#[derive(Clone)]
pub(crate) struct Site {
    client: ureq::Agent,
    address: String,
    authorization: String,
}

impl Site {
    fn new(address: String, server: &Server, password: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // The password goes nowhere else.
            .max_redirects(0)
            .proxy(None)
            // The server may close one that is idle just when it is used again.
            .max_idle_connections(0);
        let user = format!("{}:{password}", server.user);
        Self {
            client: config.build().into(),
            address,
            authorization: format!("Basic {}", BASE64_STANDARD.encode(user)),
        }
    }

    /// Returns the message with the answer. Without one it says so like a server in between would.
    fn ask(&self, asked: &Asked<'_>) -> String {
        let id = asked.id;
        let (status, body) = self.fetch(asked).unwrap_or_else(|error| {
            let body = json!({ "message": error.to_string() });
            (NO_ANSWER, body.to_string())
        });
        let is_readable = serde_json::from_str::<IgnoredAny>(&body).is_ok();
        let body = if is_readable { &body } else { "null" };
        format!(r#"{{"id":{id},"status":{status},"body":{body}}}"#)
    }

    fn fetch(&self, asked: &Asked<'_>) -> std::result::Result<(u16, String), ureq::Error> {
        let request = Request::builder()
            .method(asked.method)
            .uri(format!("{}{}", self.address, asked.path))
            .header(header::AUTHORIZATION, &self.authorization);
        let mut response = match asked.body {
            Some(body) => {
                let request = request.header(header::CONTENT_TYPE, "application/json");
                self.send(request.body(body.get())?)?
            }
            None => self.send(request.body(())?)?,
        };
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(u64::MAX);
        Ok((status, body.read_to_string()?))
    }

    fn send(
        &self,
        request: Request<impl ureq::AsSendBody>,
    ) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let configured = self.client.configure_request(request);
        self.client
            .run(configured.timeout_global(Some(ANSWER)).build())
    }

    /// Passes on the events until they end, and returns why they did. The server hears requests from
    /// the first event on.
    fn listen(
        &self,
        path: &str,
        silence: Duration,
        stdin: ChildStdin,
        hear: &(impl Fn(Said) + Clone + Send + 'static),
    ) -> Error {
        let request = self.client.get(format!("{}{path}", self.address));
        let response = request
            .header(header::AUTHORIZATION, &self.authorization)
            .header(header::ACCEPT, "text/event-stream")
            .config()
            .timeout_per_read(Some(silence))
            .build()
            .call();
        let response = match response {
            Ok(response) if response.status().is_success() => response,
            Ok(response) => return Error::other(format!("HTTP {}", response.status())),
            Err(error) => return error.into_io(),
        };
        let mut stdin = Some(stdin);
        let mut data = String::new();
        for line in BufReader::new(response.into_body().into_reader()).lines() {
            let line = match line {
                Ok(line) => line,
                Err(error) => return error,
            };
            if let Some(part) = line.strip_prefix("data:") {
                data.push_str(part);
            } else if line.is_empty() && !data.is_empty() {
                if let Some(open) = stdin.take() {
                    let answers = hear.clone();
                    hear(Said::Ready(Input::Requests {
                        site: self.clone(),
                        answer: Box::new(move |answer| answers(Said::Line(answer))),
                        _open: open,
                    }));
                }
                hear(Said::Line(format!(r#"{{"event":{data}}}"#)));
                data.clear();
            }
        }
        Error::new(ErrorKind::UnexpectedEof, "its events ended")
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

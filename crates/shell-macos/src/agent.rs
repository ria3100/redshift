// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The running agent of a session: its connection, and the process that carries what the two say.
//! An agent that is reached in another way gets a carrier of its own here; the controller only
//! knows [`Running`].

use std::path::PathBuf;
use std::thread::JoinHandle;

use redshift_agent::{Agent, Answer, Connection, Event, Image, Launch, Output, Start};
use redshift_core::workspace::Mode;

use crate::process::{Process, Report, Spawn};

/// What the user says at once.
pub(crate) struct Prompt {
    pub(crate) text: String,
    pub(crate) images: Vec<Image>,
}

pub(crate) enum Heard {
    Events(Vec<Event>),
    /// The agent is gone; why, as far as is known.
    Gone(String),
}

pub(crate) struct Running {
    /// Tells its reports from those of an earlier process of the session.
    pub(crate) serial: u64,
    launch: Launch,
    connection: Box<dyn Connection>,
    process: Process,
}

/// Every function that says something returns what came of it already.
impl Running {
    /// `report` runs on the main thread, and what it gets goes to [`Self::hear`].
    pub(crate) fn start(
        agent: &dyn Agent,
        serial: u64,
        launch: Launch,
        session: String,
        folder: PathBuf,
        log: PathBuf,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<(Self, Vec<Event>)> {
        let Start {
            arguments,
            connection,
        } = agent.launch(&launch);
        let spawn = Spawn {
            session,
            agent: agent.name(),
            program: agent.program(),
            arguments,
            folder,
            log,
        };
        let mut running = Self {
            serial,
            launch,
            connection,
            process: Process::spawn(spawn, report)?,
        };
        let output = running.connection.start();
        let events = running.pass(output);
        Ok((running, events))
    }

    /// Whether it can go on with these settings.
    pub(crate) fn serves(&self, launch: &Launch) -> bool {
        launch.is_served_by(&self.launch)
    }

    pub(crate) fn hear(&mut self, report: Report) -> Heard {
        match report {
            Report::Started(stdin) => {
                self.process.started(stdin);
                Heard::Events(Vec::new())
            }
            Report::Line(line) => {
                let output = self.connection.handle(&line);
                Heard::Events(self.pass(output))
            }
            Report::Exited(reason) => Heard::Gone(reason),
        }
    }

    pub(crate) fn say(&mut self, prompts: &[Prompt]) -> Vec<Event> {
        let mut events = Vec::new();
        for prompt in prompts {
            let output = self.connection.prompt(&prompt.text, &prompt.images);
            events.extend(self.pass(output));
        }
        events
    }

    /// Does nothing if the mode takes a new process; the next turn gets one.
    pub(crate) fn set_mode(&mut self, mode: Mode) -> Vec<Event> {
        let Some(output) = self.connection.set_mode(mode) else {
            return Vec::new();
        };
        self.launch.mode = mode;
        self.pass(output)
    }

    pub(crate) fn interrupt(&mut self) -> Vec<Event> {
        let output = self.connection.interrupt();
        self.pass(output)
    }

    pub(crate) fn answer(&mut self, approval: &str, answer: &Answer) -> Vec<Event> {
        let output = self.connection.answer(approval, answer);
        self.pass(output)
    }

    pub(crate) fn answer_questions(
        &mut self,
        inquiry: &str,
        answers: Option<&[String]>,
    ) -> Vec<Event> {
        let output = self.connection.answer_questions(inquiry, answers);
        self.pass(output)
    }

    pub(crate) fn remembered(&mut self, memo: &str, done: Result<&str, &str>) -> Vec<Event> {
        let output = self.connection.remembered(memo, done);
        self.pass(output)
    }

    /// Stops it. The thread ends when it is gone.
    pub(crate) fn end(self) -> Option<JoinHandle<()>> {
        self.process.end()
    }

    fn pass(&mut self, output: Output) -> Vec<Event> {
        self.process.write(output.send);
        for event in &output.events {
            if let Event::Ready {
                conversation: Some(id),
            } = event
            {
                self.launch.conversation = Some(id.clone());
            }
        }
        output.events
    }
}

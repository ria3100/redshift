// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The running agent of a session: its connection, and the process that carries what the two say.
//! An agent that is reached in another way gets a carrier of its own here; the controller only
//! knows [`Running`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::JoinHandle;

use redshift_agent::{
    Agent, Answer, Connection, Edits, Event, Host, Image, Launch, Onward, Output, Reply, Start,
    Trouble,
};
use redshift_core::id::new_id;
use redshift_core::text::{visible, visible_in_one_line};
use redshift_core::workspace::Mode;
use redshift_os::after;
use redshift_os::process::own_program;

use crate::gate;
use crate::places::resolve;
use crate::process::{Process, Report, Spawn};
use crate::relay::{self, Door};
use crate::snapshot::mode_name;
use redshift_protocol::message::PROTOCOL;

/// What the user says at once.
pub(crate) struct Prompt {
    /// Comes before the text.
    pub(crate) material: Option<String>,
    pub(crate) text: String,
    pub(crate) images: Vec<Image>,
}

/// Where an agent runs.
pub(crate) struct Site {
    pub(crate) session: String,
    pub(crate) folder: PathBuf,
    pub(crate) port: Option<u16>,
    pub(crate) log: PathBuf,
    /// Ends what has to be gone before it begins.
    pub(crate) after: Option<JoinHandle<()>>,
}

pub(crate) enum Heard {
    Events(Vec<Event>),
    /// The agent is gone; why, as far as is known.
    Gone(String),
    /// It never ran, for this reason.
    Unstarted(String),
}

pub(crate) struct Running {
    /// Tells its reports from those of an earlier process of the session.
    pub(crate) serial: u64,
    launch: Launch,
    connection: Box<dyn Connection>,
    process: Process,
    gate: Option<gate::Attended>,
    report: Rc<dyn Fn(Report)>,
    /// The last answer that a timer was set for.
    timed: Option<u64>,
    /// It should have workers, but works without them.
    lacks_workers: bool,
}

/// What an agent that works in `folder` has to know.
pub(crate) fn host(folder: &Path) -> std::io::Result<Host> {
    let (gate, gate_files) = gate::place();
    Ok(Host {
        folder: folder.to_path_buf(),
        executable: own_program()?.to_path_buf(),
        protocol: PROTOCOL,
        socket: relay::place(),
        token: new_id(),
        gate,
        gate_files,
        resolve,
    })
}

/// What the user can do about it, if anything.
pub(crate) fn explain(agent: &dyn Agent, trouble: &Trouble) -> String {
    let name = agent.name();
    match trouble {
        Trouble::Missing => tr!(
            "agent-not-found",
            program = agent.program().name,
            agent = name
        ),
        Trouble::NoConversation => tr!("lost-row"),
        Trouble::NoModel(model) => tr!(
            "agent-no-model",
            agent = name,
            model = visible(model).into_owned()
        ),
        Trouble::TooOld {
            found: Some(found),
            needed,
        } => tr!(
            "agent-too-old",
            agent = name,
            found = visible(found).into_owned(),
            needed = *needed
        ),
        Trouble::TooOld {
            found: None,
            needed,
        } => tr!("agent-of-unknown-version", agent = name, needed = *needed),
        Trouble::SignedOut => tr!(
            "agent-signed-out",
            agent = name,
            command = agent.guide().sign_in
        ),
        Trouble::NoAnswer => tr!("agent-no-answer", agent = name),
        Trouble::Refused(reason) => reason.clone(),
        Trouble::EditedBot(path) => tr!(
            "agent-edited-bot",
            agent = name,
            path = visible_in_one_line(path).into_owned()
        ),
        Trouble::ModeWithBot(mode) => {
            tr!("agent-mode-with-bot", agent = name, mode = mode_name(*mode))
        }
    }
}

/// Every function that says something returns what came of it already.
impl Running {
    /// `report` runs on the main thread, and what it gets goes to [`Self::hear`].
    pub(crate) fn start(
        agent: &dyn Agent,
        serial: u64,
        launch: Launch,
        site: Site,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<(Self, Vec<Event>)> {
        let Site {
            session,
            folder,
            port,
            log,
            after,
        } = site;
        let host = host(&folder)?;
        let Start {
            arguments,
            connection,
            relays,
            gate,
            server,
        } = agent.launch(&launch, &host);
        let door = relays
            .then(|| Door::open(host.socket, &host.token))
            .transpose()?;
        let gate = gate
            .map(|gate| gate::Attended::open(host.gate, host.gate_files, gate))
            .transpose()?;
        let spawn = Spawn {
            session,
            program: agent.program(),
            arguments,
            folder,
            port,
            log,
            after,
            door,
            guard: gate.as_ref().map(gate::Attended::guard),
            server,
        };
        let mut running = Self {
            serial,
            launch,
            connection,
            process: Process::spawn(spawn, report.clone())?,
            gate,
            report: Rc::new(report),
            timed: None,
            lacks_workers: false,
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
            Report::Started(input) => {
                self.process.started(input);
                Heard::Events(Vec::new())
            }
            Report::Line(line) => {
                let output = self.connection.handle(&line);
                Heard::Events(self.pass(output))
            }
            Report::Relay(stream) => {
                self.process.relays(stream);
                Heard::Events(Vec::new())
            }
            Report::Relayed(message) => {
                let output = self.connection.relayed(&message);
                Heard::Events(self.pass(output))
            }
            Report::Overdue(awaited) => {
                let output = self.connection.give_up(awaited);
                Heard::Events(self.pass(output))
            }
            Report::Missing => Heard::Events(vec![Event::Broken(Trouble::Missing)]),
            Report::Exited(reason) => Heard::Gone(reason),
            Report::Unstarted(reason) => Heard::Unstarted(reason),
        }
    }

    pub(crate) fn say(&mut self, prompts: &[Prompt]) -> Vec<Event> {
        let mut events = Vec::new();
        for prompt in prompts {
            let output =
                self.connection
                    .prompt(prompt.material.as_deref(), &prompt.text, &prompt.images);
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

    /// Holds from the next edit on, also in a turn that goes on. Without workers nobody else edits.
    pub(crate) fn set_edits(&mut self, edits: Edits) {
        let edits = if self.lacks_workers {
            Edits::Allowed
        } else {
            edits
        };
        let told = self.connection.set_edits(edits);
        self.process.write(told);
        if let Some(gate) = &self.gate {
            gate.set(edits);
        }
    }

    pub(crate) fn lacks_workers(&self) -> bool {
        self.lacks_workers
    }

    /// Whether the conversation is certainly where it was before the turn that `trouble` ended.
    pub(crate) fn is_as_before(&self, trouble: &Trouble) -> bool {
        match trouble {
            // No process began.
            Trouble::Missing => true,
            Trouble::NoConversation => false,
            _ => self.connection.is_as_before(),
        }
    }

    pub(crate) fn leaves_work(&self) -> bool {
        self.connection.leaves_work()
    }

    pub(crate) fn onward(&self) -> Onward {
        self.connection.onward()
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
        answers: Option<&[Reply]>,
    ) -> Vec<Event> {
        let output = self.connection.answer_questions(inquiry, answers);
        self.pass(output)
    }

    /// What came of a call of one of the app's tools.
    pub(crate) fn returned(&mut self, call: &str, result: Result<&str, &str>) -> Vec<Event> {
        let output = self.connection.returned(call, result);
        self.pass(output)
    }

    pub(crate) fn set_working(&self, works: bool) {
        self.process.set_working(works);
    }

    /// Lets it end, and then what it leaves. The thread ends with them.
    pub(crate) fn end(self) -> Option<JoinHandle<()>> {
        self.process.end()
    }

    /// Stops it and all that it started, whether they listen or not. The thread ends with them.
    pub(crate) fn force_end(self) -> Option<JoinHandle<()>> {
        self.process.force_end()
    }

    fn pass(&mut self, output: Output) -> Vec<Event> {
        self.process.write(output.send);
        self.process.write_to_relay(output.relay);
        for event in &output.events {
            match event {
                Event::Ready {
                    conversation: Some(id),
                } => self.launch.conversation = Some(id.clone()),
                Event::NoWorkers(_) => {
                    self.lacks_workers = true;
                    self.set_edits(Edits::Allowed);
                }
                _ => {}
            }
        }
        if let Some((awaited, limit)) = self.connection.awaits()
            && self.timed != Some(awaited)
        {
            self.timed = Some(awaited);
            let report = self.report.clone();
            after(limit.as_secs_f64(), move || {
                report(Report::Overdue(awaited));
            });
        }
        output.events
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use redshift_agent::Role;

    use super::*;

    /// The ID of a call, and what came of it.
    type Returned = (String, Result<String, String>);

    /// Passes on what comes of its calls, and does nothing else.
    struct Caller(Sender<Returned>);

    /// Says that a command still runs that it left in the background, and does nothing else.
    struct Leaver(Caller);

    impl Connection for Leaver {
        fn start(&mut self) -> Output {
            self.0.start()
        }

        fn handle(&mut self, message: &str) -> Output {
            self.0.handle(message)
        }

        fn prompt(&mut self, material: Option<&str>, text: &str, images: &[Image]) -> Output {
            self.0.prompt(material, text, images)
        }

        fn set_mode(&mut self, mode: Mode) -> Option<Output> {
            self.0.set_mode(mode)
        }

        fn interrupt(&mut self) -> Output {
            self.0.interrupt()
        }

        fn answer(&mut self, id: &str, answer: &Answer) -> Output {
            self.0.answer(id, answer)
        }

        fn answer_questions(&mut self, id: &str, answers: Option<&[Reply]>) -> Output {
            self.0.answer_questions(id, answers)
        }

        fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Output {
            self.0.returned(id, result)
        }

        fn leaves_work(&self) -> bool {
            true
        }
    }

    /// An agent that is idle, with a command that it left running.
    pub(crate) fn leaver(process: Process) -> Running {
        let (mut running, _) = caller(process);
        running.connection = Box::new(Leaver(Caller(channel().0)));
        running
    }

    impl Connection for Caller {
        fn start(&mut self) -> Output {
            Output::default()
        }

        fn handle(&mut self, _message: &str) -> Output {
            Output::default()
        }

        fn prompt(&mut self, _: Option<&str>, _: &str, _: &[Image]) -> Output {
            Output::default()
        }

        fn set_mode(&mut self, _mode: Mode) -> Option<Output> {
            None
        }

        fn interrupt(&mut self) -> Output {
            Output::default()
        }

        fn answer(&mut self, _id: &str, _answer: &Answer) -> Output {
            Output::default()
        }

        fn answer_questions(&mut self, _id: &str, _answers: Option<&[Reply]>) -> Output {
            Output::default()
        }

        fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Output {
            let result = result.map(str::to_owned).map_err(str::to_owned);
            let _ = self.0.send((id.to_owned(), result));
            Output::default()
        }
    }

    impl Running {
        pub(crate) fn is_working(&self) -> bool {
            self.process.is_working()
        }

        pub(crate) fn lose_workers(&mut self) {
            self.lacks_workers = true;
        }
    }

    /// An agent that runs as `process`, and what its calls return.
    pub(crate) fn caller(process: Process) -> (Running, Receiver<Returned>) {
        let (returns, returned) = channel();
        (running(process, Box::new(Caller(returns))), returned)
    }

    pub(crate) fn running(process: Process, connection: Box<dyn Connection>) -> Running {
        Running {
            serial: 1,
            launch: Launch {
                conversation: None,
                resume: false,
                cut: None,
                mode: Mode::Ask,
                model: None,
                effort: None,
                bot: None,
                role: Role::Errand,
            },
            connection,
            process,
            gate: None,
            report: Rc::new(|_| {}),
            timed: None,
            lacks_workers: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_agent::Gate;
    use redshift_core::agent::AgentId;
    use redshift_core::timeline::NoWorkers;

    use super::testing::caller;
    use super::*;
    use crate::process::testing::idle;

    #[test]
    fn the_file_of_a_bot_that_was_edited_shows_in_one_line() {
        let trouble = Trouble::EditedBot("/bots/a\n\u{202E}b/SOUL.md".into());
        let agent = redshift_agent::agent(&AgentId::ClaudeCode).unwrap();
        let text = explain(agent, &trouble);
        assert!(text.contains("/bots/a⟨U+000A⟩⟨U+202E⟩b/SOUL.md"), "{text}");
    }

    #[test]
    fn an_agent_without_workers_can_edit_at_once() {
        let (mut agent, _returned) = caller(idle());
        let (socket, files) = gate::place();
        let gate = Gate {
            file: None,
            allows: "yes".into(),
            refuses: "no".into(),
        };
        agent.gate = Some(gate::Attended::open(socket, files, gate).unwrap());
        let refuses = |agent: &Running| agent.gate.as_ref().unwrap().refuses();
        agent.set_edits(Edits::Refused);
        assert!(refuses(&agent));
        agent.pass(Output {
            events: vec![Event::NoWorkers(NoWorkers::NoHook)],
            ..Output::default()
        });
        assert!(!refuses(&agent));
        agent.set_edits(Edits::Refused);
        assert!(!refuses(&agent), "there is nobody to leave them to");
    }
}

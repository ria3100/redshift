// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Asks the agents' programs about themselves, each on a thread of its own. What is asked and what
//! the answers mean is the agent's to know ([`Agent::health`]). Every program that is asked something
//! and may not answer runs here: with [`answer`] if it is told all at once, with [`hear_out`] if it
//! has to be talked to.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use redshift_agent::{Agent, Answered, Ask, Connection, Event, Health, Offers, Output, Start};
use redshift_core::usage::Usage;
use redshift_os::group::{Signal, lead_group, tell_group};
use redshift_os::on_main;

use crate::carrier::{Carrier, Said};
use crate::process::{command_of, find_program, writer};
use crate::work::spawn;

/// A program that takes longer for one answer is ended.
const LIMIT: Duration = Duration::from_secs(30);
/// Between asking it to end and ending it.
const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(30);
/// Bytes of an answer that are read. Some list all commands and skills of the user.
const MAX_ANSWER: usize = 8_000_000;

/// The groups of the programs that run now, to end them when the app quits. A group is taken out
/// before its ID can go to another.
static RUNNING: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// `report` runs on the main thread, with `None` if the program is not there.
pub(crate) fn health(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Health>) + Send + 'static,
) {
    spawn(move || {
        let program = agent.program();
        let health = find_program(program.name, program.folders)
            .map(|_| agent.health(&mut Asked::new(agent)));
        on_main(move || report(health));
    });
}

/// `report` runs on the main thread, with `None` if the agent did not say.
pub(crate) fn offers(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Offers>) + Send + 'static,
) {
    spawn(move || {
        let offers = agent.offers(&mut Asked::new(agent));
        on_main(move || report(offers));
    });
}

/// `report` runs on the main thread, with `None` if the agent did not say.
pub(crate) fn usage(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Usage>) + Send + 'static,
) {
    spawn(move || {
        let usage = agent.usage(&mut Asked::new(agent));
        on_main(move || report(usage));
    });
}

/// Ends the programs that still run.
pub(crate) fn end_all() {
    for group in running().drain(..) {
        tell_group(group, Signal::Kill);
    }
}

/// How long an answer is waited for.
#[derive(Clone, Copy)]
pub(crate) struct Until<'a> {
    pub(crate) limit: Duration,
    /// Whether nobody wants the answer any more.
    pub(crate) stopped: &'a dyn Fn() -> bool,
}

impl From<Duration> for Until<'_> {
    fn from(limit: Duration) -> Self {
        Self {
            limit,
            stopped: &|| false,
        }
    }
}

/// Asks the agent's program.
pub(crate) struct Asked<'a> {
    agent: &'a dyn Agent,
    until: Until<'a>,
}

impl<'a> Asked<'a> {
    fn new(agent: &'a dyn Agent) -> Self {
        Self::until(agent, LIMIT.into())
    }

    /// `until` holds for each answer.
    pub(crate) fn until(agent: &'a dyn Agent, until: Until<'a>) -> Self {
        Self { agent, until }
    }
}

impl Ask for Asked<'_> {
    fn run(&mut self, arguments: &[&str], input: &str) -> Option<Answered> {
        let mut command = command_of(&self.agent.program())?;
        command.args(arguments);
        answer(command, input, self.until)
    }

    fn talk(&mut self, start: Start) -> Option<Vec<Event>> {
        let mut command = command_of(&self.agent.program())?;
        command.current_dir(std::env::temp_dir());
        hear_out(command, start, self.until)
    }
}

/// Runs a program to its end, with an input of a few lines at most. `None` if it did not end by
/// itself in time.
pub(crate) fn answer<'a>(
    mut command: Command,
    input: &str,
    until: impl Into<Until<'a>>,
) -> Option<Answered> {
    command
        // Not in a project: some programs read settings from the folder they are in.
        .current_dir(std::env::temp_dir())
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, group) = begin(&mut command)?;
    if let Some(mut stdin) = child.stdin.take() {
        // One that does not read it has ended, which shows below.
        let _ = stdin.write_all(input.as_bytes());
    }
    let said = child.stdout.take().map(read);
    let complained = child.stderr.take().map(read);
    let success = wait(&mut child, group, until.into())?;
    let text = |heard: Heard<Vec<u8>>| String::from_utf8_lossy(&heard.all()).into_owned();
    Some(Answered {
        success,
        said: text(said?),
        complained: text(complained?),
    })
}

/// Runs a program to its end and lets the connection talk to it, without a word from the user. Its
/// input is closed once no answer is awaited, or came in the time the connection has for it, which is
/// to end it. Returns what was heard, also if it
/// had to be ended; `None` if it did not run.
pub(crate) fn hear_out<'a>(
    mut command: Command,
    start: Start,
    until: impl Into<Until<'a>>,
) -> Option<Vec<Event>> {
    command
        .args(start.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let carrier = Carrier::new(start.server, &mut command);
    let (mut child, group) = begin(&mut command)?;
    let pipes = child.stdin.take().zip(child.stdout.take());
    let heard = pipes.map(|(stdin, stdout)| converse(start.connection, carrier, stdin, stdout));
    wait(&mut child, group, until.into());
    Some(heard?.all())
}

fn begin(command: &mut Command) -> Option<(Child, i32)> {
    lead_group(command);
    let mut running = running();
    let child = command.spawn().ok()?;
    let group = i32::try_from(child.id()).ok()?;
    running.push(group);
    Some((child, group))
}

/// Whether it succeeded; `None` if it did not end by itself.
fn wait(child: &mut Child, group: i32, until: Until<'_>) -> Option<bool> {
    let began = Instant::now();
    let mut asked_to_end: Option<Instant> = None;
    loop {
        let is_over = began.elapsed() > until.limit || (until.stopped)();
        {
            let mut running = running();
            // Waiting for it frees its ID.
            let ended = child.try_wait();
            if !matches!(ended, Ok(None)) {
                running.retain(|other| *other != group);
                return ended
                    .ok()?
                    .filter(|_| asked_to_end.is_none())
                    .map(|end| end.success());
            }
            if running.contains(&group) {
                if let Some(asked) = asked_to_end {
                    if asked.elapsed() > GRACE {
                        tell_group(group, Signal::Kill);
                    }
                } else if is_over {
                    asked_to_end = Some(Instant::now());
                    tell_group(group, Signal::End);
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

/// What came through a pipe so far.
struct Heard<T> {
    kept: Arc<Mutex<T>>,
    ended: Receiver<()>,
}

impl<T: Default + Send + 'static> Heard<T> {
    /// `listen` reads on a thread of its own, to the end of the pipe.
    fn new(listen: impl FnOnce(&Mutex<T>) + Send + 'static) -> Self {
        let (send, ended) = channel();
        let kept = Arc::new(Mutex::new(T::default()));
        let shared = kept.clone();
        spawn(move || {
            listen(&shared);
            let _ = send.send(());
        });
        Self { kept, ended }
    }

    /// Once the program is over. A process it left behind may hold the pipe; what the program itself
    /// said is there by then.
    fn all(self) -> T {
        let _ = self.ended.recv_timeout(GRACE);
        std::mem::take(&mut *self.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn read(mut pipe: impl Read + Send + 'static) -> Heard<Vec<u8>> {
    Heard::new(move |kept: &Mutex<Vec<u8>>| {
        let mut chunk = [0; 8192];
        // Read to its end, so that writing more does not stop the program.
        while let Ok(count @ 1..) = pipe.read(&mut chunk) {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            let room = MAX_ANSWER.saturating_sub(kept.len());
            kept.extend_from_slice(&chunk[..count.min(room)]);
        }
    })
}

/// Reads while the program runs: an answer may not fit in a pipe's buffer.
fn converse(
    mut connection: Box<dyn Connection>,
    carrier: Carrier,
    stdin: ChildStdin,
    stdout: ChildStdout,
) -> Heard<Vec<Event>> {
    Heard::new(move |kept: &Mutex<Vec<Event>>| {
        let (send, said) = channel();
        spawn(move || {
            let lines = BufReader::new(stdout).lines().map_while(Result::ok);
            carrier.carry(stdin, lines, move |said| {
                let _ = send.send(said);
            });
        });
        let mut input = None;
        let mut due: Option<(u64, Instant)> = None;
        let mut given_up = None;
        let mut untold = Vec::new();
        let mut output = connection.start();
        loop {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(output.events);
            untold.extend(output.send);
            if let Some(input) = &input {
                for message in untold.drain(..) {
                    // One that does not read it has ended, which shows in its output.
                    let _ = Sender::send(input, message);
                }
            }
            let awaits = connection.awaits();
            if awaits.is_none() {
                input = None;
            }
            if due.map(|(awaited, _)| awaited) != awaits.map(|(awaited, _)| awaited) {
                due = awaits.map(|(awaited, limit)| (awaited, Instant::now() + limit));
            }
            let next = match due.filter(|(awaited, _)| given_up != Some(*awaited)) {
                Some((_, at)) => said.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => said.recv().map_err(RecvTimeoutError::from),
            };
            output = match next {
                Ok(Said::Ready(mut to)) => {
                    input = Some(writer(move |message| to.say(message)));
                    Output::default()
                }
                Ok(Said::Line(line)) => connection.handle(&line),
                Ok(Said::Lost(_)) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    given_up = due.map(|(awaited, _)| awaited);
                    given_up.map_or_else(Output::default, |awaited| connection.give_up(awaited))
                }
            };
        }
    })
}

fn running() -> std::sync::MutexGuard<'static, Vec<i32>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use redshift_agent::{Answer, Image, Reply, Standing};
    use redshift_core::agent::AgentId;
    use redshift_core::id::new_id;
    use redshift_core::workspace::Mode;

    use super::*;

    /// Asks one thing, and awaits something until it has the answer.
    #[derive(Default)]
    struct Curious {
        is_answered: bool,
    }

    impl Connection for Curious {
        fn start(&mut self) -> Output {
            Output {
                send: vec!["question".into()],
                ..Output::default()
            }
        }

        fn handle(&mut self, message: &str) -> Output {
            self.is_answered |= message == "answer";
            Output {
                events: vec![Event::Text(message.into())],
                ..Output::default()
            }
        }

        fn awaits(&self) -> Option<(u64, Duration)> {
            (!self.is_answered).then_some((1, LIMIT))
        }

        fn prompt(&mut self, _: Option<&str>, _: &str, _: &[Image]) -> Output {
            Output::default()
        }

        fn set_mode(&mut self, _: Mode) -> Option<Output> {
            None
        }

        fn interrupt(&mut self) -> Output {
            Output::default()
        }

        fn answer(&mut self, _: &str, _: &Answer) -> Output {
            Output::default()
        }

        fn answer_questions(&mut self, _: &str, _: Option<&[Reply]>) -> Output {
            Output::default()
        }

        fn returned(&mut self, _: &str, _: Result<&str, &str>) -> Output {
            Output::default()
        }
    }

    /// What is heard of a program that is this script, and how long that took.
    fn hear(script: &str, limit: Duration) -> (Vec<String>, Duration) {
        let start = Start {
            arguments: vec!["-c".into(), script.into()],
            connection: Box::new(Curious::default()),
            relays: false,
            gate: None,
            server: None,
        };
        let began = Instant::now();
        let events = hear_out(Command::new("/bin/sh"), start, limit).expect("it runs");
        let said = events.into_iter().map(|event| match event {
            Event::Text(text) => text,
            other => panic!("{other:?}"),
        });
        (said.collect(), began.elapsed())
    }

    /// Hears a script that says `hello` between `before` and `after`, and is ended soon. It gets more
    /// time only if it was ended before it said that, which a busy Mac can cause.
    fn hear_first_word(before: &str, after: &str) -> (Vec<String>, Duration) {
        let mark = std::env::temp_dir().join(format!("redshift-check-{}", new_id()));
        let script = format!("{before}\necho hello; : > '{}'\n{after}", mark.display());
        let mut limit = Duration::from_millis(200);
        while limit < LIMIT / 2 {
            let heard = hear(&script, limit);
            if std::fs::remove_file(&mark).is_ok() {
                return heard;
            }
            limit *= 2;
        }
        panic!("it never said anything");
    }

    #[test]
    fn a_late_answer_is_heard_and_then_the_input_ends() {
        // `cat` ends with the input, and says what else came through it.
        let script = "read -r asked; sleep 0.3; echo \"$asked\"; echo answer; cat; echo over";
        let (said, took) = hear(script, LIMIT);
        assert_eq!(said, ["question", "answer", "over"]);
        assert!(took < LIMIT, "it ended by itself");
    }

    #[test]
    fn the_input_stays_open_until_the_answer() {
        // It stops working on the answer when the input ends, as the app-server of Codex does.
        let script = "exec 3<&0; read -r asked
            (cat <&3 >/dev/null; kill $$) & sleep 0.5; echo answer; wait";
        let (said, _) = hear(script, LIMIT);
        assert_eq!(said, ["answer"]);
    }

    #[test]
    fn one_that_does_not_answer_is_ended() {
        let (said, took) = hear_first_word("", "exec sleep 60");
        assert_eq!(said, ["hello"], "what it did say is kept");
        assert!(took < LIMIT);
        let (said, took) = hear_first_word("trap '' TERM", "while :; do sleep 1; done");
        assert_eq!(said, ["hello"]);
        assert!(took < LIMIT, "also if it does not listen");
    }

    /// OpenCode, in whose place a script runs that has `server`.
    struct Served {
        server: String,
    }

    impl Ask for Served {
        fn run(&mut self, _: &[&str], _: &str) -> Option<Answered> {
            Some(Answered {
                success: true,
                said: "opencode v2.7.0".into(),
                complained: String::new(),
            })
        }

        fn talk(&mut self, start: Start) -> Option<Vec<Event>> {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &format!("echo '{}'; exec /bin/cat", self.server)]);
            hear_out(command, start, LIMIT)
        }
    }

    #[test]
    fn a_server_without_models_is_signed_out_soon_and_late_models_are_heard() {
        use crate::carrier::testing::{EVENTS, reply, serve};
        let open_code = redshift_agent::agent(&AgentId::OpenCode).unwrap();
        for (is_late, standing) in [(false, Standing::SignedOut), (true, Standing::Usable)] {
            let is_there = Arc::new(Mutex::new(false));
            let server = serve(move |asked, mut stream| match &*asked.what {
                "get /api/event" => {
                    stream.write_all(EVENTS.as_bytes()).unwrap();
                    std::thread::sleep(Duration::from_secs(1));
                    if is_late {
                        *is_there.lock().unwrap() = true;
                        let event = "data: {\"type\":\"model.updated\",\"data\":{}}\n\n";
                        write!(stream, "{:x}\r\n{event}\r\n", event.len()).unwrap();
                    }
                    std::thread::sleep(LIMIT);
                }
                "get /api/info" => reply(stream, 200, r#"{"version":"2.7.0"}"#),
                "get /api/model" if *is_there.lock().unwrap() => {
                    let model = r#"{"id":"a","providerID":"b","name":"A","enabled":true}"#;
                    reply(stream, 200, &format!(r#"{{"data":[{model}]}}"#));
                }
                _ => reply(stream, 200, r#"{"data":[]}"#),
            });
            let began = Instant::now();
            let health = open_code.health(&mut Served { server });
            assert_eq!(health.standing, standing);
            assert!(began.elapsed() < LIMIT / 2, "{:?}", began.elapsed());
        }
    }

    #[test]
    fn what_a_program_leaves_running_does_not_hold_up_what_it_said() {
        let (said, took) = hear("echo answer; sleep 40 &", LIMIT);
        assert_eq!(said, ["answer"]);
        assert!(took < LIMIT);
    }

    #[test]
    fn a_program_that_is_told_all_at_once_is_not_waited_for_either() {
        let mut silent = Command::new("/bin/sh");
        silent.args(["-c", "cat; exec sleep 60"]);
        assert_eq!(answer(silent, "a\n", Duration::from_millis(200)), None);
        let mut late = Command::new("/bin/sh");
        late.args([
            "-c",
            "read -r asked; sleep 0.3; echo \"$asked\"; echo no >&2; exit 3",
        ]);
        let answered = answer(late, "a\nb\n", LIMIT).expect("it ends");
        assert_eq!((&*answered.said, &*answered.complained), ("a\n", "no\n"));
        assert!(!answered.success);
    }
}

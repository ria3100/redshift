// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is asked in a dialog, and what comes of the answer. A screen has one dialog at a
//! time, and the app goes on meanwhile: what a question is about may be gone or different by the
//! time it is asked, and again once it is answered.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use redshift_core::attention::Snooze;
use redshift_core::id::new_id;
use redshift_core::schedule::{BotRef, Schedule};
use redshift_core::start::PullStart;
use redshift_core::text::visible;
use redshift_core::workspace::{Mode, Place};
use redshift_os::{after, time_offset};

use super::mention::{self, Unclear};
use super::merge::{self, Deal};
use super::removal::{Going, Tidied};
use super::reply::{self, Post};
use super::screen::{Screen, ScreenId};
use super::{State, attention, moved, now, removal, settle, with};
use crate::memory::Memory;
use crate::work::Kept;
use crate::{bots, profile, snapshot};
use redshift_protocol::contract::Step;
use redshift_protocol::message::{Answer, Question, ToScreen};

/// What a question is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum About {
    Notice {
        title: String,
        message: String,
        /// Every screen has it.
        is_everywhere: bool,
    },
    AddProject {
        /// That of the action.
        number: u32,
    },
    /// The folder of the project is gone.
    NoFolder {
        project: String,
    },
    /// Where it is now.
    MovedProject {
        project: String,
    },
    /// Whether to go to `folder` although this means what is to be `agreed` to.
    UseFolder {
        project: String,
        folder: PathBuf,
        agreed: moved::Agreed,
    },
    Attach {
        session: String,
    },
    Snooze {
        sessions: Vec<String>,
    },
    Rename {
        session: String,
    },
    RemoveProject {
        project: String,
        going: Going,
    },
    /// `kept` is what its worktree has, if there is one.
    DeleteSession {
        session: String,
        kept: Option<Kept>,
    },
    /// Several, and how many more cannot be deleted now.
    DeleteSessions {
        goes: Vec<Tidied>,
        busy: usize,
    },
    /// Sessions of a schedule that have nothing to lose.
    Tidy {
        goes: Vec<Tidied>,
    },
    /// The cleanup command `run` takes long, or else failed.
    Cleanup {
        removal: String,
        run: String,
        runs: bool,
    },
    /// The worktree is not as the user was told when they agreed to the removal.
    Changed {
        removal: String,
        session: String,
        kept: Kept,
        then: Vec<Tidied>,
    },
    DeleteSchedule {
        schedule: String,
    },
    /// A command that runs, to stop it and let go of its output.
    CloseRun {
        run: String,
    },
    /// A shell in which programs run.
    CloseShell {
        shell: String,
    },
    /// Programs run in the shells of some of them.
    Archive {
        sessions: Vec<String>,
    },
    DeleteBot {
        project: Option<String>,
        bot: String,
    },
    /// New sessions begin with full access.
    FullByDefault,
    /// `step` pushes to the branch that others start from.
    PushToMain {
        session: String,
        step: Step,
        branch: String,
    },
    Merge(Box<Deal>),
    /// What the user says on GitHub.
    Post(Box<Post>),
    /// Which of two bots a name in a message means.
    WhichBot(Box<Unclear>),
    /// To begin with the code of someone else, which the setup command and the agent may run.
    ForeignPull {
        session: String,
        pull: PullStart,
        author: String,
    },
}

impl About {
    /// The window has to ask it if the screen is gone: something waits for the answer, or the user
    /// would not know. Without an answer to any other nothing happens.
    fn outlasts_screen(&self) -> bool {
        match self {
            Self::Cleanup { .. } | Self::Changed { .. } => true,
            Self::Notice { is_everywhere, .. } => !is_everywhere,
            _ => false,
        }
    }
}

/// The dialogs of a screen.
#[derive(Default)]
pub(super) struct Questions {
    asked: Option<Asked>,
    waiting: VecDeque<About>,
    /// The user is asked whether to quit, or the app does.
    on_hold: bool,
}

impl Questions {
    pub(super) fn are_open(&self) -> bool {
        self.asked.is_some() || !self.waiting.is_empty() || self.on_hold
    }

    /// The user is asked about it, or will be.
    pub(super) fn has(&self, about: &About) -> bool {
        let asked = self.asked.iter().map(|asked| &asked.about);
        asked.chain(&self.waiting).any(|other| other == about)
    }
}

struct Asked {
    id: String,
    about: About,
    question: Question,
}

impl State {
    pub(super) fn ask_user(&mut self, at: ScreenId, about: About) {
        let at = if about.outlasts_screen() {
            self.screens.or_window(at)
        } else {
            at
        };
        if let Some(screen) = self.screens.get_mut(at) {
            screen.questions.waiting.push_back(about);
            self.ask_next(at);
        }
    }

    /// Has the window ask what still matters of a screen that is gone.
    pub(super) fn hand_over(&mut self, questions: Questions) {
        let asked = questions.asked.map(|asked| asked.about);
        for about in asked.into_iter().chain(questions.waiting) {
            if about.outlasts_screen() {
                self.ask_user(ScreenId::WINDOW, about);
            } else if let About::WhichBot(unclear) = about {
                self.give_unclear_back(*unclear);
            }
        }
    }

    /// Without `at`, on every screen. `words` are the title and the message.
    pub(super) fn tell_user(&mut self, at: Option<ScreenId>, words: impl Fn() -> (String, String)) {
        let is_everywhere = at.is_none();
        let all = at.map_or_else(|| self.screens.ids(), |at| vec![self.screens.or_window(at)]);
        for at in all {
            if let Some((title, message)) = self.made_for(at, |_| words()) {
                let about = About::Notice {
                    title,
                    message,
                    is_everywhere,
                };
                self.ask_user(at, about);
            }
        }
    }

    /// Asks once more what the screen may not have heard, or else what waits. Not what there is
    /// nothing to ask about any more.
    pub(super) fn ask_again(&mut self, at: ScreenId) {
        let asked = (self.screens.get_mut(at)).and_then(|screen| screen.questions.asked.take());
        let Some(asked) = asked else {
            return self.ask_next(at);
        };
        if self.question(at, &asked.about).is_none() {
            after(0.0, move || void(at, asked.about));
            return self.ask_next(at);
        }
        let (id, question) = (asked.id.clone(), asked.question.clone());
        if let Some(screen) = self.screens.get_mut(at) {
            screen.questions.asked = Some(asked);
        }
        self.send_to(at, ToScreen::Ask { id, question });
    }

    /// Asks what waits, unless a dialog is open. Leaves out what is not to be asked any more.
    fn ask_next(&mut self, at: ScreenId) {
        while let Some(screen) = self.screens.get_mut(at)
            && screen.feed.is_open()
            && screen.questions.asked.is_none()
            && !screen.questions.on_hold
            && let Some(about) = screen.questions.waiting.pop_front()
        {
            let Some(question) = self.question(at, &about) else {
                // Not here: it needs the state.
                after(0.0, move || void(at, about));
                continue;
            };
            let id = new_id();
            if let Some(screen) = self.screens.get_mut(at) {
                screen.questions.asked = Some(Asked {
                    id: id.clone(),
                    about,
                    question: question.clone(),
                });
            }
            self.send_to(at, ToScreen::Ask { id, question });
        }
    }

    fn rename(&mut self, session: &str, name: &str) {
        if let Some(session) = self.workspace.session_mut(session) {
            session.rename(&visible(name));
        }
    }

    /// In the language of the screen. `None` if there is nothing to ask any more.
    fn question(&self, at: ScreenId, about: &About) -> Option<Question> {
        self.made_for(at, |_| self.question_about(about)).flatten()
    }

    fn question_about(&self, about: &About) -> Option<Question> {
        Some(match about {
            About::Notice { title, message, .. } => Question::Notice {
                title: visible(title).into_owned(),
                message: visible(message).into_owned(),
            },
            About::AddProject { .. } => question_of_new_project(),
            About::NoFolder { .. } | About::MovedProject { .. } | About::UseFolder { .. } => {
                self.question_of_moving(about)?
            }
            About::Attach { session } => {
                self.workspace.session(session)?;
                Question::Files
            }
            About::Snooze { sessions } => self.question_of_time(sessions)?,
            About::Rename { session } => {
                let entry = self.workspace.session(session)?;
                if !entry.can_be_renamed() || self.is_removing(session) {
                    return None;
                }
                Question::Text {
                    title: tr!("rename-title"),
                    message: tr!("rename-note"),
                    label: tr!("rename-field"),
                    text: entry.name().to_owned(),
                    button: tr!("rename-button"),
                }
            }
            About::FullByDefault => question_of_full_access(),
            About::PushToMain {
                session,
                step,
                branch,
            } => self.question_of_main(session, *step, branch)?,
            About::Merge(deal) => self.question_of_merge(deal)?,
            About::Post(post) => self.question_of_post(post)?,
            About::WhichBot(unclear) => self.question_of_which(unclear)?,
            About::ForeignPull {
                session, author, ..
            } => self.question_of_foreign_pull(session, author)?,
            About::RemoveProject { project, going } => self.question_of_project(project, going)?,
            About::DeleteSession { session, kept } => {
                let entry = self.workspace.session(session)?;
                if !self.can_delete(session) {
                    return None;
                }
                let losses = match kept {
                    None => tr!("dialog-delete-session-message"),
                    Some(kept) => {
                        removal::losses(tr!("dialog-delete-worktree-message"), kept.left.as_ref())
                    }
                };
                let stops = self.about_stopping([&**session].into_iter());
                let parts: Vec<_> = [losses].into_iter().chain(stops).collect();
                Question::Confirm {
                    title: tr!(
                        "dialog-delete-session-title",
                        title = entry.name().to_owned()
                    ),
                    message: parts.join("\n\n"),
                    button: tr!("dialog-delete-button"),
                }
            }
            About::DeleteSessions { goes, busy } => self.question_of_sessions(goes, *busy)?,
            About::Tidy { goes } => self.question_of_tidying(goes)?,
            About::Cleanup { removal, run, runs } => {
                self.question_of_cleanup(removal, run, *runs)?
            }
            About::Changed {
                removal,
                session,
                kept,
                ..
            } => {
                self.workspace.session(session)?;
                let is_there = self.is_removal(removal);
                is_there.then(|| self.question_of_change(removal, kept))?
            }
            About::DeleteSchedule { schedule } => {
                let count = self.count_schedules(|other| other.id == *schedule);
                (count > 0).then(|| Question::Confirm {
                    title: tr!("schedules-delete-title"),
                    message: tr!("schedules-delete-message"),
                    button: tr!("dialog-delete-button"),
                })?
            }
            About::CloseRun { run } => self.question_of_run(run)?,
            About::CloseShell { shell } => self.question_of_shell(shell)?,
            About::Archive { sessions } => self.question_of_archive(sessions)?,
            About::DeleteBot { project, bot } => self.question_of_bot(project.as_deref(), bot)?,
        })
    }

    fn question_of_time(&self, sessions: &[String]) -> Option<Question> {
        let can = sessions.iter().any(|session| self.can_snooze(session));
        can.then(|| Question::Time {
            title: tr!("attention-choose-title"),
            button: tr!("attention-choose-button"),
            first: now() + attention::SOONEST,
            suggested: Snooze::Tomorrow.until(now(), time_offset),
        })
    }

    fn question_of_tidying(&self, goes: &[Tidied]) -> Option<Question> {
        let goes: Vec<&String> = (goes.iter())
            .map(|(session, _)| session)
            .filter(|session| self.may_tidy(session))
            .collect();
        let count = goes.len();
        let in_folder = goes.iter().filter(|id| {
            let session = self.workspace.session(id);
            session.is_some_and(|session| matches!(session.place, Place::Folder))
        });
        let message = match in_folder.count() {
            0 => tr!("schedules-tidy-message"),
            all if all == count => tr!("schedules-tidy-in-folder"),
            _ => format!(
                "{}\n\n{}",
                tr!("schedules-tidy-message"),
                tr!("schedules-tidy-some-in-folder")
            ),
        };
        (count > 0).then(|| Question::Confirm {
            title: tr!("schedules-tidy-title", count = count),
            message,
            button: tr!("dialog-delete-button"),
        })
    }

    fn question_of_bot(&self, project: Option<&str>, bot: &str) -> Option<Question> {
        let path = bots::place(&self.home(project)?, bot)?;
        path.symlink_metadata().ok()?;
        let message = match project {
            Some(id) => {
                let path = &self.workspace.project(id)?.path;
                let memory = Memory::of_project(&profile::bots(), path, bot);
                let folder = memory.map(|memory| memory.folder());
                match folder.filter(|folder| folder.exists()) {
                    Some(folder) => tr!(
                        "dialog-delete-project-bot-memory",
                        folder = snapshot::with_tilde(&folder)
                    ),
                    None => tr!("dialog-delete-project-bot-message"),
                }
            }
            None => tr!("dialog-delete-bot-message"),
        };
        Some(Question::Confirm {
            title: tr!("dialog-delete-bot-title", folder = visible(bot)),
            message: self.with_schedules(message, |schedule| is_with(schedule, project, bot)),
            button: tr!("dialog-delete-bot-button"),
        })
    }

    /// Adds to a question how many schedules go too.
    fn with_schedules(&self, message: String, goes: impl Fn(&Schedule) -> bool) -> String {
        match self.count_schedules(goes) {
            0 => message,
            count => format!("{message}\n\n{}", tr!("schedules-go-too", count = count)),
        }
    }
}

fn question_of_full_access() -> Question {
    Question::Confirm {
        title: tr!("dialog-default-full-title"),
        message: tr!("dialog-default-full-message"),
        button: tr!("dialog-default-full-confirm"),
    }
}

fn question_of_new_project() -> Question {
    Question::Folder {
        message: tr!("dialog-add-project-message"),
        button: tr!("dialog-add-project-button"),
    }
}

/// Whether the bot, of the project or the user's own, works for the schedule.
pub(super) fn is_with(schedule: &Schedule, project: Option<&str>, bot: &str) -> bool {
    match (&schedule.plan.bot, project) {
        (Some(BotRef::Own(folder)), None) => folder == bot,
        (Some(BotRef::Project(folder)), Some(project)) => {
            folder == bot && schedule.plan.project == project
        }
        _ => false,
    }
}

/// The dialog of the question `id` did not open, so it waits again.
pub fn unasked(at: ScreenId, id: &str) {
    with(|state| {
        let questions = &mut state.screens.get_mut(at)?.questions;
        let asked = questions.asked.take_if(|asked| asked.id == id)?;
        questions.waiting.push_front(asked.about);
        state.ask_next(at);
        Some(())
    });
}

/// The user answered the question `id`, or closed what they were told.
pub fn answered(at: ScreenId, id: &str, answer: Answer) {
    let asked = with(|state| {
        let asked = &mut state.screens.get_mut(at)?.questions.asked;
        asked.take_if(|asked| asked.id == id)
    });
    let Some(Asked {
        about, question, ..
    }) = asked.flatten()
    else {
        return;
    };
    if !matches!(about, About::Notice { .. }) {
        follow(at, about, &question, answer);
        settle();
    }
    with(|state| state.ask_next(at));
}

fn add_project(at: ScreenId, number: u32, chosen: &[String]) {
    if let Some(folder) = chosen.first() {
        with(|state| {
            state.as_part_of(number, |state| state.add_project(at, Path::new(folder)));
        });
    }
}

/// Does what the user decided, if that is still about the same.
fn follow(at: ScreenId, about: About, asked: &Question, answer: Answer) {
    // What comes of it goes by how the command is by now.
    if let (About::Cleanup { removal, run, runs }, Answer::Chosen { index: chosen }) =
        (&about, &answer)
    {
        removal::decide(removal, run, *chosen, *runs);
        return;
    }
    if let About::CloseRun { run } = &about {
        if answer == Answer::Confirmed {
            with(|state| state.close_run(run));
        }
        return;
    }
    // The program may have ended by now.
    if let About::CloseShell { shell } = &about {
        if answer == Answer::Confirmed {
            with(|state| state.close_shell(shell));
        }
        return;
    }
    if let About::Archive { sessions } = &about {
        if answer == Answer::Confirmed {
            with(|state| state.archive_all(at, sessions));
        }
        return;
    }
    let confirmed = answer == Answer::Confirmed;
    if matches!(about, About::RemoveProject { .. }) && !confirmed {
        return;
    }
    let Some(is_now) = with(|state| state.question(at, &about)).flatten() else {
        void(at, about);
        return;
    };
    // It does not say what goes any more.
    if confirmed && matches!(about, About::DeleteBot { .. }) && *asked != is_now {
        with(|state| {
            if let Some(screen) = state.screens.get_mut(at) {
                screen.questions.waiting.push_front(about);
            }
        });
        return;
    }
    match (about, answer) {
        (
            About::Changed {
                removal,
                session,
                kept,
                then,
            },
            _,
        ) => {
            removal::end_changed(at, &removal, confirmed.then_some((&*session, kept)));
            removal::tidy_next(at, then);
        }
        (About::RemoveProject { project, going }, Answer::Confirmed) => {
            removal::begin_project(at, project, &going);
        }
        (About::DeleteSession { session, kept }, Answer::Confirmed) => {
            removal::begin_session(at, session, kept);
        }
        (About::DeleteSessions { goes, .. }, Answer::Confirmed) => {
            removal::begin_sessions(at, goes);
        }
        (About::Tidy { goes }, Answer::Confirmed) => removal::tidy_next(at, goes),
        (About::DeleteSchedule { schedule }, Answer::Confirmed) => {
            with(|state| state.drop_schedules(|other| other.id == schedule));
        }
        (About::DeleteBot { project, bot }, Answer::Confirmed) => {
            super::bots::delete(at, project.as_deref(), &bot);
        }
        (About::FullByDefault, Answer::Confirmed) => {
            with(|state| state.set_default_mode(Mode::Full));
        }
        (About::PushToMain { session, step, .. }, Answer::Confirmed) => {
            with(|state| state.go_step(at, &session, step));
        }
        (About::Merge(deal), Answer::Confirmed) => merge::begin(at, *deal),
        (About::WhichBot(unclear), answer) => mention::answered(at, *unclear, &answer),
        (About::Post(post), Answer::Chosen { index }) => reply::answered(*post, index),
        (About::ForeignPull { session, pull, .. }, Answer::Confirmed) => {
            with(|state| state.begin_with_pull(&session, pull));
        }
        (About::Snooze { sessions }, Answer::Time { seconds: until }) => {
            with(|state| state.snooze_all(at, &sessions, until));
        }
        (About::Rename { session }, Answer::Text { text: name }) => {
            // An automatic name that the user left as it was is not theirs.
            if !matches!(asked, Question::Text { text, .. } if *text == name) {
                with(|state| state.rename(&session, &name));
            }
        }
        (About::AddProject { number }, Answer::Paths { paths }) => add_project(at, number, &paths),
        (
            about @ (About::NoFolder { .. } | About::MovedProject { .. } | About::UseFolder { .. }),
            answer,
        ) => moved::follow(at, about, answer),
        (About::Attach { session }, Answer::Paths { paths }) => {
            with(|state| state.attach_files(at, &session, paths));
        }
        _ => {}
    }
}

/// What the question is about is gone, or there is nothing to decide any more.
fn void(at: ScreenId, about: About) {
    match about {
        About::Cleanup { removal, run, .. } => removal::look_again(&removal, &run),
        About::Changed { removal, then, .. } => {
            removal::end_changed(at, &removal, None);
            removal::tidy_next(at, then);
        }
        // It has ended, so there is nothing to ask.
        About::CloseRun { run } => {
            with(|state| {
                state.close_run(&run);
                state.refresh();
            });
        }
        // Something else goes by now, so the user has to agree to that.
        About::RemoveProject { project, .. } => removal::remove_project(at, project),
        About::DeleteBot { .. } => {
            with(State::read_bots);
        }
        _ => {}
    }
}

impl Screen {
    /// Nothing is asked until [`Screen::go_on`].
    pub(super) fn hold(&mut self) {
        self.questions.on_hold = true;
    }

    pub(super) fn go_on(&mut self) {
        self.questions.on_hold = false;
    }
}

/// No dialog opens until [`go_on_asking`]: the user is asked whether to quit.
pub fn hold(at: ScreenId) {
    with(|state| state.screens.get_mut(at).map(Screen::hold));
}

/// The user does not quit.
pub fn go_on_asking(at: ScreenId) {
    with(|state| {
        state.screens.get_mut(at).map(Screen::go_on);
        state.ask_next(at);
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::{Approval, Event, Last, TurnEnd};
    use redshift_core::agent::AgentId;
    use redshift_core::operation::{Kind, Operation};
    use redshift_core::schedule::{Plan, RunPlace};
    use redshift_core::timeline::ToolKind;
    use redshift_core::trigger::Trigger;
    use redshift_core::workspace::{Mode, Place, Worktree};
    use redshift_git::Left;

    use super::super::testing::{open, with_sessions};
    use super::super::{
        STATE, act, add_screen, close_screen, open_screen, part_screen, perform, shown,
    };
    use super::*;
    use redshift_protocol::contract::Action;
    use redshift_protocol::contract::SnoozeUntil;
    use redshift_protocol::message::Refusal;

    const AT: ScreenId = ScreenId::WINDOW;

    /// The sessions "a", "b" and "c" of a project, on one screen or more.
    struct App {
        data: PathBuf,
        project: String,
    }

    impl App {
        fn new() -> Self {
            let (state, data) = with_sessions();
            let project = state.workspace.projects[0].id.clone();
            STATE.set(Some(state));
            Self { data, project }
        }

        /// A schedule of the project, for the user's own bot "checker" or without one there.
        fn schedule(&self) -> String {
            let plan = Plan {
                bot: Some(BotRef::Project("checker".into())),
                project: self.project.clone(),
                instruction: "Look".into(),
                place: RunPlace::Worktree,
                trigger: Trigger::Every { minutes: 60 },
                agent: AgentId::ClaudeCode,
                model: None,
                effort: None,
                mode: Mode::Auto,
            };
            let schedule = Schedule::new(plan, now());
            let id = schedule.id.clone();
            on(|state| state.scheduling.kept.all.push(schedule));
            id
        }

        fn bot(&self) -> PathBuf {
            let folder = self.data.join("shop").join(bots::FOLDER).join("checker");
            std::fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn delete_bot(&self) {
            let project = Some(self.project.clone());
            let bot = "checker".into();
            perform(AT, Action::DeleteBot { project, bot });
        }

        fn remove_project(&self) {
            let project = self.project.clone();
            perform(AT, Action::RemoveProject { project });
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let runs: Vec<_> = on(|state| state.operations.all().cloned().collect());
            for run in runs {
                run.stop();
                run.wait();
            }
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    /// The questions that were sent to a screen since the last time.
    fn sent(at: ScreenId) -> Vec<(String, Question)> {
        shown(at, u64::MAX);
        on(|state| {
            let mut sent = Vec::new();
            state.for_screens.retain(|(to, what)| match what {
                ToScreen::Ask { id, question } if *to == at => {
                    sent.push((id.clone(), question.clone()));
                    false
                }
                _ => true,
            });
            sent
        })
    }

    /// The only question that was sent.
    fn asked() -> (String, Question) {
        let mut sent = sent(AT);
        assert_eq!(sent.len(), 1, "one dialog at a time: {sent:?}");
        sent.remove(0)
    }

    /// Nothing more is asked.
    fn is_quiet() -> bool {
        sent(AT).is_empty()
    }

    fn message((_, question): &(String, Question)) -> String {
        match question {
            Question::Confirm { message, .. } | Question::Notice { message, .. } => message.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn has_session(session: &str) -> bool {
        on(|state| state.workspace.session(session).is_some())
    }

    fn is_removing(session: &str) -> bool {
        on(|state| state.is_removing(session))
    }

    fn drop_session(session: &str) {
        on(|state| {
            state.remove_session(session);
            state.forget(session);
        });
    }

    fn delete(session: &str) {
        let session = session.into();
        perform(AT, Action::DeleteSession { session });
    }

    fn end_turn(session: &str) {
        let (how, last) = (TurnEnd::Done, Last::Unknown);
        on(|state| state.happened(session, Event::TurnEnded { how, last }));
    }

    fn worktree(folder: &Path) -> Place {
        Place::Worktree(Worktree {
            root: folder.to_path_buf(),
            folder: folder.to_path_buf(),
            branch: "fix".into(),
            base: "b".into(),
            base_branch: None,
        })
    }

    fn kept(files: usize) -> Kept {
        Kept {
            left: Some(Left {
                files,
                ..Left::default()
            }),
            moment: None,
        }
    }

    #[test]
    fn several_sessions_are_deleted_after_one_question() {
        let _app = App::new();
        let goes = vec![("a".to_owned(), Some(kept(1))), ("b".to_owned(), None)];
        on(|state| state.ask_user(AT, About::DeleteSessions { goes, busy: 1 }));
        let (id, question) = asked();
        let Question::Confirm { title, message, .. } = question else {
            panic!("it is to be confirmed");
        };
        assert_eq!(title, tr!("dialog-delete-sessions-title", count = 2));
        for part in [
            tr!("removal-worktrees-stay", count = 1),
            tr!("removal-sessions-busy", count = 1),
        ] {
            assert!(message.contains(&part), "{message}");
        }
        assert!(!is_removing("a") && !is_removing("b"));
        answered(AT, &id, Answer::Confirmed);
        assert!(is_removing("a") && is_removing("b"), "both at once");
    }

    #[test]
    fn a_session_is_deleted_once_the_user_agrees() {
        let _app = App::new();
        delete("a");
        let (id, _) = asked();
        assert!(!is_removing("a"), "nothing goes before the answer");
        answered(AT, "another", Answer::Confirmed);
        assert!(!is_removing("a"), "it answers another question");
        answered(AT, &id, Answer::Confirmed);
        assert!(is_removing("a"));
        delete("b");
        let (id, _) = asked();
        answered(AT, &id, Answer::Cancelled);
        assert!(!is_removing("b"));
        answered(AT, &id, Answer::Confirmed);
        assert!(!is_removing("b"), "it was answered already");
    }

    #[test]
    fn a_session_that_is_gone_is_not_deleted_again() {
        let _app = App::new();
        delete("a");
        let (id, _) = asked();
        drop_session("a");
        answered(AT, &id, Answer::Confirmed);
        assert_eq!(on(|state| state.removals.len()), 0);
        assert!(has_session("b") && has_session("c"));
    }

    #[test]
    fn a_turn_that_ends_meanwhile_does_not_ask_again() {
        let _app = App::new();
        on(|state| state.lives.get_mut("a").unwrap().working_since = Some(now()));
        delete("a");
        let (id, _) = asked();
        end_turn("a");
        assert!(on(|state| state.workspace.session("a").is_some()));
        answered(AT, &id, Answer::Confirmed);
        assert!(is_removing("a"));
        assert!(is_quiet());
    }

    #[test]
    fn a_project_is_asked_about_again_only_if_more_or_less_goes() {
        let app = App::new();
        app.remove_project();
        let first = asked();
        answered(AT, &first.0, Answer::Confirmed);
        assert!(is_removing("a"), "nothing changed");
        assert!(is_quiet());

        let app = App::new();
        app.remove_project();
        let first = asked();
        drop_session("a");
        answered(AT, &first.0, Answer::Confirmed);
        assert!(!is_removing("b"), "the user agreed to something else");
        let second = asked();
        assert_ne!(message(&first), message(&second));
        app.schedule();
        answered(AT, &second.0, Answer::Confirmed);
        let third = asked();
        assert_ne!(message(&second), message(&third), "a schedule goes too");
        answered(AT, &third.0, Answer::Confirmed);
        assert!(is_removing("b"));
        assert!(is_quiet());
    }

    /// A command that goes on, in the session.
    fn run(app: &App, session: &str) {
        let operation = Operation {
            id: "dev".into(),
            name: "Dev server".into(),
            command: "sleep 30".into(),
            kind: Kind::Stays,
        };
        on(|state| {
            let project = state.workspace.project_mut(&app.project).unwrap();
            project.operations = vec![operation];
        });
        let (session, operation) = (session.into(), "dev".into());
        perform(AT, Action::RunOperation { session, operation });
    }

    fn work_in(session: &str) {
        on(|state| state.lives.get_mut(session).unwrap().working_since = Some(now()));
    }

    #[test]
    fn a_question_says_what_is_stopped() {
        let app = App::new();
        let cancelled = || {
            let asked = asked();
            answered(AT, &asked.0, Answer::Cancelled);
            message(&asked)
        };
        delete("a");
        let nothing = cancelled();
        assert!(!nothing.contains("stopped"), "nothing runs: {nothing}");
        app.remove_project();
        assert!(!cancelled().contains("stopped"));
        work_in("a");
        run(&app, "b");
        delete("a");
        let agent = cancelled();
        assert!(agent.contains("still working") && !agent.contains("command"));
        delete("b");
        let command = cancelled();
        assert!(!command.contains("still working") && command.contains("command"));
        app.remove_project();
        let both = cancelled();
        assert!(both.contains("still working") && both.contains("command"));
        assert_eq!(on(|state| state.active_runs("b").len()), 1, "it goes on");
    }

    #[test]
    fn an_agent_that_ends_meanwhile_does_not_ask_again_about_a_project() {
        let app = App::new();
        work_in("a");
        app.remove_project();
        let (id, _) = asked();
        end_turn("a");
        answered(AT, &id, Answer::Confirmed);
        assert!(is_quiet(), "no more goes than the user agreed to");
        assert!(is_removing("a"));
    }

    #[test]
    fn archiving_leaves_the_session_and_says_before_that_it_stops_commands() {
        let app = App::new();
        let archive = |session: &str| {
            let (session, on) = (session.into(), true);
            perform(AT, Action::SetArchived { session, on });
        };
        let selected = || on(|state| state.screens.selected(AT).map(str::to_owned));
        let stops = |session: &str| on(|state| state.archive_stops(session));
        archive("a");
        assert_eq!(selected(), None, "its app says where the user goes on to");
        on(|state| state.go_on_to(AT, Some("b")));
        run(&app, "c");
        assert!(stops("c") && !stops("b"));
        let run = on(|state| state.operations.all().next().unwrap().clone());
        archive("c");
        assert_eq!(selected().as_deref(), Some("b"), "another was archived");
        assert!(run.wait(), "it was stopped");
        assert!(is_quiet(), "nothing is asked or told");
        archive("b");
        assert_eq!(selected(), None);
    }

    #[test]
    fn a_change_does_not_matter_if_the_user_cancels() {
        let app = App::new();
        app.remove_project();
        let (id, _) = asked();
        drop_session("a");
        answered(AT, &id, Answer::Cancelled);
        assert!(is_quiet());
        assert!(!is_removing("b"));
    }

    #[test]
    fn a_project_that_is_empty_or_gone_is_not_asked_about_again() {
        let app = App::new();
        app.remove_project();
        let (id, _) = asked();
        ["a", "b", "c"].into_iter().for_each(drop_session);
        answered(AT, &id, Answer::Confirmed);
        assert!(is_quiet(), "nothing goes with it any more");
        assert_eq!(on(|state| state.removals.len()), 1);

        let app = App::new();
        app.remove_project();
        let (id, _) = asked();
        on(|state| state.workspace.remove_project(&app.project));
        answered(AT, &id, Answer::Confirmed);
        assert!(is_quiet());
        assert_eq!(on(|state| state.removals.len()), 0);
    }

    #[test]
    fn a_bot_is_asked_about_again_only_if_more_or_less_goes() {
        let app = App::new();
        app.bot();
        let schedule = app.schedule();
        app.delete_bot();
        let first = asked();
        on(|state| state.drop_schedules(|other| other.id == schedule));
        answered(AT, &first.0, Answer::Confirmed);
        assert!(app.bot().exists());
        let second = asked();
        assert_ne!(message(&first), message(&second));
        answered(AT, &second.0, Answer::Cancelled);
        assert!(is_quiet());
    }

    #[test]
    fn a_bot_that_is_gone_is_not_deleted_again() {
        let app = App::new();
        let folder = app.bot();
        let schedule = app.schedule();
        app.delete_bot();
        let (id, _) = asked();
        std::fs::remove_dir_all(folder).unwrap();
        answered(AT, &id, Answer::Confirmed);
        assert!(is_quiet(), "nor does it say that this failed");
        let is_there = |state: &mut State| state.count_schedules(|other| other.id == schedule);
        assert_eq!(on(is_there), 1);
    }

    #[test]
    fn a_schedule_is_deleted_unless_it_is_gone() {
        let app = App::new();
        let [first, second] = [app.schedule(), app.schedule()];
        let count = || on(|state| state.count_schedules(|_| true));
        let delete = |schedule: &str| {
            let schedule = schedule.to_owned();
            perform(AT, Action::DeleteSchedule { schedule });
        };
        delete(&first);
        let (id, _) = asked();
        on(|state| state.drop_schedules(|other| other.id == first));
        answered(AT, &id, Answer::Confirmed);
        assert_eq!(count(), 1);
        delete(&second);
        answered(AT, &asked().0, Answer::Confirmed);
        assert_eq!(count(), 0);
        delete(&second);
        assert!(is_quiet());
    }

    #[test]
    fn a_snooze_goes_by_the_session_at_the_time_of_the_answer() {
        let _app = App::new();
        let snooze = |session: &str| {
            let (session, until) = (session.into(), SnoozeUntil::Choose);
            perform(AT, Action::Snooze { session, until });
        };
        let is_snoozed = |session: &str| {
            on(|state| {
                let session = state.workspace.session(session);
                session.is_some_and(|session| session.snoozed_until.is_some())
            })
        };
        snooze("b");
        answered(
            AT,
            &asked().0,
            Answer::Time {
                seconds: now() + 600,
            },
        );
        assert!(is_snoozed("b"));

        snooze("a");
        let (id, _) = asked();
        let approval = Approval {
            id: "x".into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: "ls".into(),
            text: "ls".into(),
            reason: None,
            session_scope: Vec::new(),
        };
        on(|state| state.happened("a", Event::ApprovalRequested(approval)));
        answered(
            AT,
            &id,
            Answer::Time {
                seconds: now() + 600,
            },
        );
        assert!(!is_snoozed("a"), "it waits for the user by now");

        snooze("c");
        let (id, _) = asked();
        drop_session("c");
        answered(
            AT,
            &id,
            Answer::Time {
                seconds: now() + 600,
            },
        );
        assert!(!has_session("c"));
    }

    #[test]
    fn a_session_gets_the_name_that_the_user_gives_it() {
        let _app = App::new();
        let ask = || {
            let session = "b".into();
            perform(AT, Action::AskToRename { session });
            let (id, question) = asked();
            let Question::Text { text, .. } = question else {
                panic!("a text");
            };
            (id, text)
        };
        let answer = |id: &str, name: &str| answered(AT, id, Answer::Text { text: name.into() });
        let given = || on(|state| state.workspace.session("b").unwrap().given_name.clone());
        let automatic = on(|state| state.workspace.session("b").unwrap().title.clone());

        let (id, text) = ask();
        assert_eq!(text, automatic);
        answer(&id, &text);
        assert_eq!(given(), None, "left as it was");

        answer(&ask().0, "Login\u{202e} page");
        let name = on(|state| state.workspace.session("b").unwrap().name().to_owned());
        assert_eq!(name, visible("Login\u{202e} page"));
        let (id, text) = ask();
        assert_eq!(text, name);
        answered(AT, &id, Answer::Cancelled);
        assert_eq!(given(), Some(name));

        answer(&ask().0, " ");
        assert_eq!(given(), None);

        let (id, _) = ask();
        drop_session("b");
        answer(&id, "Late");
        assert!(!has_session("b"));
    }

    #[test]
    fn a_session_that_nothing_was_said_in_is_not_renamed() {
        let _app = App::new();
        on(|state| state.workspace.session_mut("b").unwrap().title.clear());
        let session = "b".into();
        perform(AT, Action::AskToRename { session });
        assert!(is_quiet());
    }

    #[test]
    fn files_are_not_attached_to_a_session_that_is_gone() {
        let _app = App::new();
        let choose = || {
            let session = "a".into();
            perform(AT, Action::ChooseFiles { session });
        };
        let paths = || Answer::Paths {
            paths: vec!["/etc/hosts".into()],
        };
        choose();
        answered(AT, &asked().0, paths());
        assert_eq!(on(|state| state.lives["a"].attaching.len()), 1);
        choose();
        let (id, _) = asked();
        drop_session("a");
        answered(AT, &id, paths());
        assert!(!on(|state| state.lives.contains_key("a")));
        choose();
        assert!(is_quiet());
    }

    #[test]
    fn a_folder_becomes_a_project_with_a_session() {
        let app = App::new();
        let folder = app.data.join("new");
        std::fs::create_dir_all(&folder).unwrap();
        perform(AT, Action::AddProject);
        answered(AT, &asked().0, Answer::Cancelled);
        assert_eq!(on(|state| state.workspace.projects.len()), 1);
        perform(AT, Action::AddProject);
        let paths = Answer::Paths {
            paths: vec![folder.to_string_lossy().into_owned()],
        };
        answered(AT, &asked().0, paths);
        assert_eq!(on(|state| state.workspace.projects.len()), 2);
        assert_eq!(on(|state| state.workspace.sessions.len()), 4);
    }

    #[test]
    fn a_screen_hears_which_session_its_action_began() {
        let app = App::new();
        let began = || {
            let sent = on(|state| std::mem::take(&mut state.for_screens));
            let began = sent.into_iter().filter_map(|(at, it)| match it {
                ToScreen::Began { number, session } => Some((at, number, session)),
                _ => None,
            });
            began.collect::<Vec<_>>()
        };
        let selected = || on(|state| state.screens.selected(AT).unwrap().to_owned());
        let begins = || Action::NewSession {
            project: None,
            bot: None,
            in_folder: false,
        };
        act(AT, 5, begins(), None);
        let first = selected();
        assert_eq!(began(), [(AT, 5, first.clone())]);
        act(AT, 6, begins(), None);
        assert_eq!(selected(), first, "nothing was said in it yet");
        assert_eq!(began(), [(AT, 6, first)]);
        perform(AT, begins());
        assert_eq!(began(), [], "no screen counts it");

        let folder = app.data.join("new");
        std::fs::create_dir_all(&folder).unwrap();
        act(AT, 7, Action::AddProject, None);
        let question = asked().0;
        act(AT, 8, Action::ToggleSidebar, None);
        let paths = Answer::Paths {
            paths: vec![folder.to_string_lossy().into_owned()],
        };
        answered(AT, &question, paths);
        assert_eq!(began(), [(AT, 7, selected())], "also after a while");
    }

    #[test]
    fn only_sessions_that_still_have_nothing_to_lose_are_tidied() {
        let app = App::new();
        let tidy = || {
            on(|state| {
                for session in ["b", "c"] {
                    let session = state.workspace.session_mut(session).unwrap();
                    session.place = worktree(&app.data);
                    session.schedule = Some("s".into());
                }
                let goes = [("b", Some(kept(0))), ("c", None)];
                let goes = goes.map(|(session, kept)| (session.to_owned(), kept));
                let goes = goes.to_vec();
                state.ask_user(AT, About::Tidy { goes });
            });
        };
        tidy();
        let first = asked();
        on(|state| state.lives.get_mut("b").unwrap().working_since = Some(now()));
        answered(AT, &first.0, Answer::Confirmed);
        assert!(!is_removing("b"), "the agent works there by now");
        assert!(is_removing("c"));
        assert!(is_quiet());
        let goes = vec![("b".to_owned(), Some(kept(0)))];
        on(|state| state.ask_user(AT, About::Tidy { goes }));
        assert!(is_quiet(), "none is left");
    }

    #[test]
    fn a_worktree_that_changed_is_only_deleted_if_the_user_agrees_again() {
        for answer in [Answer::Confirmed, Answer::Cancelled] {
            let _app = App::new();
            delete("a");
            answered(AT, &asked().0, Answer::Confirmed);
            let removal = on(|state| state.removals[0].id.clone());
            on(|state| {
                state.ask_user(
                    AT,
                    About::Changed {
                        removal,
                        session: "a".into(),
                        kept: kept(1),
                        then: Vec::new(),
                    },
                );
            });
            let (id, _) = asked();
            assert!(has_session("a"));
            let goes = answer == Answer::Confirmed;
            answered(AT, &id, answer);
            assert_eq!(has_session("a"), !goes);
            assert!(!is_removing("a"), "the removal is over either way");
        }
    }

    #[test]
    fn dialogs_open_one_by_one() {
        let _app = App::new();
        delete("a");
        delete("b");
        on(|state| state.tell_user(Some(AT), || ("t".into(), "m".into())));
        delete("c");
        let (id, _) = asked();
        // What the next one is about is gone before its turn.
        drop_session("b");
        answered(AT, &id, Answer::Cancelled);
        let notice = asked();
        assert_eq!(message(&notice), "m");
        answered(AT, &notice.0, Answer::Cancelled);
        answered(AT, &asked().0, Answer::Confirmed);
        assert!(is_removing("c") && !is_removing("a"));
    }

    #[test]
    fn what_the_user_is_told_hides_nothing() {
        let _app = App::new();
        let words = || ("t\u{202E}".into(), "remote: m\u{202E}".into());
        on(|state| state.tell_user(Some(AT), words));
        let (title, message) = ("t⟨U+202E⟩".into(), "remote: m⟨U+202E⟩".into());
        assert_eq!(asked().1, Question::Notice { title, message });
    }

    #[test]
    fn nothing_is_asked_while_the_user_is_asked_whether_to_quit() {
        let _app = App::new();
        delete("a");
        let (first, _) = asked();
        hold(AT);
        // It did not open yet.
        unasked(AT, &first);
        delete("b");
        assert!(is_quiet());
        go_on_asking(AT);
        let (first, _) = asked();
        hold(AT);
        answered(AT, &first, Answer::Confirmed);
        assert!(is_removing("a"), "it was open already");
        assert!(is_quiet());
        go_on_asking(AT);
        answered(AT, &asked().0, Answer::Confirmed);
        assert!(is_removing("b"));
    }

    #[test]
    fn a_question_is_asked_on_the_screen_it_comes_from() {
        let _app = App::new();
        let other = on(|state| {
            let other = state.screens.add(Some("b".into()));
            open(state, other);
            other
        });
        delete("a");
        let session = "b".into();
        perform(other, Action::DeleteSession { session });
        let ((one, _), [(two, _)]) = (asked(), &sent(other)[..]) else {
            panic!("each has one dialog");
        };
        answered(AT, two, Answer::Confirmed);
        assert!(!is_removing("b"), "it was not asked there");
        answered(other, two, Answer::Confirmed);
        assert!(is_removing("b") && !is_removing("a"));
        answered(AT, &one, Answer::Cancelled);
        on(|state| state.tell_user(None, || ("t".into(), "m".into())));
        assert_eq!((sent(AT).len(), sent(other).len()), (1, 1));
    }

    /// Another Mac's screen.
    fn far() -> ScreenId {
        let far = add_screen().unwrap();
        open_screen(far, "ja", None);
        far
    }

    fn told(message: &str) -> impl Fn() -> (String, String) {
        move || ("t".into(), message.into())
    }

    /// The session "a" is being deleted, but the user has to agree again; and they are told "m".
    fn leave_open(at: ScreenId) {
        on(|state| {
            let about = About::Changed {
                removal: state.removals[0].id.clone(),
                session: "a".into(),
                kept: kept(1),
                then: Vec::new(),
            };
            state.ask_user(at, about);
            state.tell_user(Some(at), told("m"));
        });
    }

    /// The window asks what [`leave_open`] left, and nothing else.
    fn asks_the_rest() {
        let changed = asked();
        assert!(matches!(changed.1, Question::Confirm { .. }));
        answered(AT, &changed.0, Answer::Confirmed);
        assert!(!has_session("a"), "the removal goes on");
        let notice = asked();
        assert_eq!(message(&notice), "m");
        answered(AT, &notice.0, Answer::Cancelled);
        assert!(is_quiet());
    }

    #[test]
    fn the_window_asks_what_a_screen_that_is_gone_left_open() {
        for is_asked_already in [true, false] {
            for window_is_open in [true, false] {
                let _app = App::new();
                let far = far();
                delete("a");
                answered(AT, &asked().0, Answer::Confirmed);
                if is_asked_already {
                    leave_open(far);
                }
                // Nothing happens without an answer to the first, and the window has the other too.
                on(|state| {
                    let (session, kept) = ("b".into(), None);
                    state.ask_user(far, About::DeleteSession { session, kept });
                    state.tell_user(None, told("all"));
                });
                let (all, _) = asked();
                answered(AT, &all, Answer::Cancelled);
                if !window_is_open {
                    close_screen(AT);
                }
                close_screen(far);
                if !is_asked_already {
                    leave_open(far);
                }
                if !window_is_open {
                    let is_for_window = |(to, what): &(ScreenId, ToScreen)| {
                        *to == AT && matches!(what, ToScreen::Ask { .. })
                    };
                    assert!(!on(|state| state.for_screens.iter().any(is_for_window)));
                    open_screen(AT, "en", None);
                }
                asks_the_rest();
                assert!(has_session("b"));
            }
        }
    }

    #[test]
    fn a_screen_that_comes_back_still_asks_what_it_asked() {
        let _app = App::new();
        let far = far();
        let session = "b".into();
        perform(far, Action::SelectSession { session });
        let session = "a".into();
        perform(far, Action::DeleteSession { session });
        let first = sent(far).remove(0);
        part_screen(far);
        on(|state| {
            state.for_screens.clear();
            state.tell_user(Some(far), told("m"));
        });
        let asks = |(_, what): &(ScreenId, ToScreen)| matches!(what, ToScreen::Ask { .. });
        assert!(
            !on(|state| state.for_screens.iter().any(asks)),
            "nobody is asked"
        );
        open_screen(far, "ja", None);
        let again = sent(far).remove(0);
        assert_eq!(again.0, first.0);
        assert!(on(|state| state.screens.selected(far) == Some("b")));
        answered(far, &first.0, Answer::Confirmed);
        assert!(is_removing("a"));
        assert_eq!(message(&sent(far).remove(0)), "m");
    }

    #[test]
    fn what_a_screen_asked_is_void_if_it_is_gone_when_the_screen_comes_back() {
        let _app = App::new();
        let far = far();
        let session = "a".into();
        perform(far, Action::DeleteSession { session });
        let (id, _) = sent(far).remove(0);
        part_screen(far);
        drop_session("a");
        open_screen(far, "ja", None);
        assert_eq!(sent(far), Vec::new());
        answered(far, &id, Answer::Confirmed);
        assert!(!is_removing("a") && is_quiet());
    }

    #[test]
    fn the_window_asks_what_a_screen_that_does_not_come_back_left_open() {
        let _app = App::new();
        let far = far();
        delete("a");
        answered(AT, &asked().0, Answer::Confirmed);
        leave_open(far);
        part_screen(far);
        assert!(is_quiet(), "the screen may come back");
        close_screen(far);
        asks_the_rest();
    }

    #[test]
    fn a_late_answer_from_a_screen_that_is_gone_does_nothing() {
        let _app = App::new();
        let far = far();
        let session = "a".into();
        perform(far, Action::DeleteSession { session });
        let (id, _) = sent(far).remove(0);
        close_screen(far);
        answered(far, &id, Answer::Confirmed);
        assert!(!is_removing("a") && is_quiet());
    }

    #[test]
    fn another_mac_chooses_no_files_here() {
        let app = App::new();
        let far = far();
        let session = "a".to_owned();
        let paths = vec![app.data.to_string_lossy().into_owned()];
        for action in [
            Action::AddProject,
            Action::ChooseProjectFolder {
                project: app.project.clone(),
            },
            Action::ChooseFiles {
                session: session.clone(),
            },
            Action::Attach { session, paths },
            Action::RevealProject {
                project: app.project.clone(),
            },
            Action::RevealSession {
                session: "a".into(),
            },
        ] {
            act(far, 7, action, None);
        }
        assert_eq!(sent(far), Vec::new());
        on(|state| {
            let reveals =
                |(_, what): &(ScreenId, ToScreen)| matches!(what, ToScreen::Reveal { .. });
            assert!(!state.for_screens.iter().any(reveals));
            let refused = ToScreen::Refused {
                number: 7,
                why: Refusal::Elsewhere,
            };
            let told = state.for_screens.iter();
            let told = told.filter(|(at, what)| *at == far && *what == refused);
            assert_eq!(told.count(), 6);
            assert!(state.lives["a"].attaching.is_empty());
        });
    }
}

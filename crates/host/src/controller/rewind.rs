// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Starting over from a message, and undoing that once. Until the user sends the message, only
//! what the composer shows is another; the conversation and the files follow together.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use redshift_agent::Agent;
use redshift_core::draft::{Again, Drafts};
use redshift_core::errand::{self, Said};
use redshift_core::id::new_id;
use redshift_core::quote::split_message;
use redshift_core::rewind::{Halfway, Moment, Origin, Point, Rewind, Stage, overlap};
use redshift_core::spent::Tally;
use redshift_core::timeline::{Attachment, Item, Notice};
use redshift_core::workspace::{Activity, Place, Session, message_with};
use redshift_os::lock::SharedLock;

use super::screen::ScreenId;
use super::{Live, State, after, now, refresh_soon, report_error, with};
use crate::leftovers;
use crate::operation::Stopping;
use crate::rewind::{self, Around, Files, Job, Outcome, Plan};
use redshift_protocol::contract::Action;
use redshift_protocol::message::RedoKind;

/// Seconds between two looks whether a Git of an earlier host still writes.
const WRITER_POLL: f64 = 0.5;

/// What the user is about to do instead of sending a new message.
pub(crate) struct Redo {
    pub(crate) id: String,
    pub(crate) purpose: Purpose,
    /// Take the files back too.
    pub(crate) files: bool,
    /// Where they would go, if they can go at all.
    pub(crate) wanted: Option<Moment>,
    /// `None` while that is found out.
    pub(crate) plan: Option<Result<Plan, String>>,
    /// Tells the answer to the last look from older ones.
    looks: u64,
    /// Why nothing came of it.
    pub(crate) problem: Option<String>,
    pub(crate) runs: bool,
    /// What to go on with once what has these IDs is here.
    held: Option<(Said, Vec<String>)>,
}

pub(crate) enum Purpose {
    Again {
        /// The position of the message. What is written in its place is in [`Drafts::again`].
        item: usize,
    },
    Undo,
}

impl Redo {
    /// It does not go on without what has this ID. Its text is still in the field.
    pub(super) fn let_go_of(&mut self, id: &str) {
        self.held
            .take_if(|(_, awaits)| awaits.iter().any(|other| other == id));
    }

    pub(super) fn new(purpose: Purpose, wanted: Option<Moment>, files: bool) -> Self {
        Self {
            id: new_id(),
            purpose,
            files: files && wanted.is_some(),
            wanted,
            plan: None,
            looks: 0,
            problem: None,
            runs: false,
            held: None,
        }
    }
}

/// A Git that an earlier host began to take files back with, which goes on without that.
pub(super) struct Writer {
    /// Where it may write.
    grounds: Vec<PathBuf>,
    /// `None` if that cannot be told.
    pub(super) process: Option<u32>,
}

/// Goes on with what waits for it once it has ended, however it did.
pub(super) fn wait_for_writer() {
    if with(|state| state.writer.is_some()) != Some(true) {
        return;
    }
    after(WRITER_POLL, || {
        if with(State::look_at_writer) == Some(true) {
            refresh_soon();
        }
        wait_for_writer();
    });
}

impl State {
    /// Looks at launch whether a Git of an earlier one still writes: then a session is halfway.
    pub(super) fn find_writer(&mut self) {
        let sessions = self.workspace.sessions.iter();
        let halfway = sessions.filter(|session| session.halfway.is_some());
        let grounds = halfway.filter_map(|session| self.workspace.ground_of(session));
        let grounds: Vec<PathBuf> = grounds.map(Path::to_path_buf).collect();
        if !grounds.is_empty() {
            self.writer = Some(Writer {
                grounds,
                process: None,
            });
            self.look_at_writer();
        }
    }

    /// Returns whether something is different now.
    pub(super) fn look_at_writer(&mut self) -> bool {
        let Some(writer) = &mut self.writer else {
            return false;
        };
        if rewind::lock(&mut self.rewind_lock, self.store.root()).is_err() {
            let process = rewind::writer(self.store.root());
            return std::mem::replace(&mut writer.process, process) != process;
        }
        self.writer = None;
        let mut prepared = Vec::new();
        for (session, live) in &mut self.lives {
            live.keep_problem = None;
            if let Some(redo) = live.redo.as_mut().filter(|redo| !redo.runs) {
                redo.problem = None;
                prepared.push(session.clone());
            }
        }
        self.begin_what_waited();
        // The files were looked at while they changed.
        for session in prepared {
            self.look_back(&session);
        }
        true
    }

    /// Begins the turns that waited for their folder, if it is free now.
    fn begin_what_waited(&mut self) {
        let waits = |live: &Live| live.preparing.as_ref().is_some_and(|it| it.waits);
        let waiting = self.lives.iter().filter(|(_, live)| waits(live));
        let waiting: Vec<String> = waiting.map(|(session, _)| session.clone()).collect();
        for session in waiting {
            if !self.is_written(&session) {
                self.prepare(&session);
            }
        }
    }

    /// Whether files where the session works may be written for starting over: by what an earlier host
    /// began, or for another session now. This is the one rule for it: until then nothing begins there
    /// that reads or changes files.
    pub(super) fn is_written(&self, session: &str) -> bool {
        self.writer_at(session).is_some() || self.goes_back_beside(session)
    }

    /// What an earlier host began, if that may write where the session works.
    pub(super) fn writer_at(&self, session: &str) -> Option<&Writer> {
        let writer = self.writer.as_ref()?;
        let ground = self.workspace.ground_of(self.workspace.session(session)?)?;
        let mut grounds = writer.grounds.iter();
        grounds
            .any(|written| overlap(written, ground))
            .then_some(writer)
    }

    /// Files are being taken back for another session where this one works. That one goes on itself.
    fn goes_back_beside(&self, session: &str) -> bool {
        let ground = |id: &str| self.workspace.ground_of(self.workspace.session(id)?);
        let mut lives = self.lives.iter();
        lives.any(|(other, live)| {
            let redo = live.redo.as_ref();
            other != session
                && redo.is_some_and(|redo| redo.runs && redo.files)
                && ground(session)
                    .zip(ground(other))
                    .is_some_and(|(one, other)| overlap(one, other))
        })
    }

    /// Whether the last time the session started over can be undone.
    pub(super) fn can_undo(&self, session: &str) -> bool {
        let live = self.lives.get(session);
        live.is_some_and(|live| live.rewind.is_some() && live.redo.is_none())
            && !self.is_cleared(session)
    }

    pub(super) fn perform_rewind(&mut self, action: Action) {
        match action {
            Action::BeginRedo { session, row } => {
                self.begin_redo(&session, usize::try_from(row).unwrap_or_default());
            }
            Action::SetRedoFiles { session, on } => {
                if let Some(redo) = self.redo_mut(&session) {
                    redo.files = on && redo.wanted.is_some();
                    redo.problem = None;
                    self.look_back(&session);
                }
            }
            Action::CancelRedo { session } => {
                if self.redo_mut(&session).is_some() {
                    self.lose_redo(&session);
                }
            }
            Action::BeginUndo { session } => self.begin_undo(&session),
            Action::Undo { session } => self.redo(&session, Said::default()),
            Action::KeepUnfinished { session } => {
                self.open(&session);
                if self.is_unfinished(&session)
                    && let Some(live) = self.lives.get_mut(&session)
                    && !live.redo.as_ref().is_some_and(|redo| redo.runs)
                {
                    // The agent would write beside a Git that still does.
                    if let Err(problem) = rewind::lock(&mut self.rewind_lock, self.store.root()) {
                        live.keep_problem = Some(problem);
                        return;
                    }
                    live.keep_problem = None;
                    live.rewind = None;
                    let entry = self.workspace.session_mut(&session);
                    let forgot = match entry.and_then(|entry| entry.halfway.take()) {
                        Some(Halfway::Unreadable) => self.store.set_rewind_aside(&session),
                        _ => self.store.remove_rewind(&session),
                    };
                    report_error("forget an undo", forgot);
                    self.lose_redo(&session);
                }
            }
            _ => {}
        }
    }

    /// What the user prepares, unless it is being done already.
    fn redo_mut(&mut self, session: &str) -> Option<&mut Redo> {
        let redo = self.lives.get_mut(session)?.redo.as_mut();
        redo.filter(|redo| !redo.runs)
    }

    pub(super) fn redo_to_leave(&self, session: &str) -> Option<RedoKind> {
        let redo = self.lives.get(session)?.redo.as_ref();
        redo.filter(|redo| !redo.runs).map(|redo| {
            if matches!(redo.purpose, Purpose::Undo) {
                RedoKind::Undo
            } else {
                RedoKind::Message
            }
        })
    }

    pub(super) fn is_rewinding(&self, session: &str) -> bool {
        let live = self.lives.get(session);
        live.and_then(|live| live.redo.as_ref())
            .is_some_and(|redo| redo.runs)
    }

    /// The app ended while files were being taken back, or they could not be put back.
    pub(super) fn is_unfinished(&self, session: &str) -> bool {
        let entry = self.workspace.session(session);
        entry.is_some_and(|entry| entry.halfway.is_some())
    }

    /// The agent is not to hear anything now.
    pub(super) fn is_closed(&self, session: &str) -> bool {
        self.is_rewinding(session) || self.is_unfinished(session) || self.is_removing(session)
    }

    /// The agent can be told something: nothing keeps it from hearing, this version knows it, and it
    /// has the conversation.
    pub(super) fn can_hear(&self, session: &str) -> bool {
        let entry = self.workspace.session(session);
        !self.is_closed(session)
            && !entry.is_some_and(Session::is_lost)
            && self.agent_of(session).is_some()
    }

    /// The user can send a message, if only to wait for later, or start over with it.
    pub(super) fn takes_message(&self, session: &str) -> bool {
        let live = self.lives.get(session);
        let prepares = live.is_some_and(|live| live.redo.is_some());
        self.agent_of(session).is_some()
            && !self.is_unfinished(session)
            && (!prepares || self.can_redo(session))
    }

    /// What is prepared can be done now, if only to stop the agent and see what changes.
    pub(super) fn can_redo(&self, session: &str) -> bool {
        let Some(live) = self.lives.get(session) else {
            return false;
        };
        let Some(redo) = &live.redo else {
            return false;
        };
        let is_open = match redo.purpose {
            Purpose::Again { .. } => !self.is_closed(session),
            Purpose::Undo => !redo.runs && !self.is_removing(session),
        };
        let works = live.activity() != Activity::Idle;
        is_open && (!redo.files || works || matches!(redo.plan, Some(Ok(_))))
    }

    fn begin_redo(&mut self, session: &str, item: usize) {
        self.open(session);
        let starts_over = |agent: &dyn Agent| agent.abilities().starts_over;
        if self.is_closed(session)
            || self.is_cleared(session)
            || !self.agent_of(session).is_some_and(starts_over)
        {
            return;
        }
        self.leave_redo(session);
        let has_worktree = self.has_worktree(session);
        let (Some(live), Some(entry)) =
            (self.lives.get_mut(session), self.workspace.session(session))
        else {
            return;
        };
        let point = live.exchange.timeline.point(item);
        let Some(point) = point.filter(|point| entry.can_start_over(point)) else {
            return;
        };
        let wanted = point.moment.clone().filter(|_| has_worktree);
        let Some(Item::User {
            text,
            mentions,
            attachments,
            quotes,
            ..
        }) = live.exchange.timeline.items().get(item)
        else {
            return;
        };
        let (own, quotes) = split_message(text, quotes.as_deref());
        let said = Said {
            text: own.to_owned(),
            mentions: mentions.clone(),
        };
        let attachments = attachments.clone();
        let quotes = quotes.into_iter().map(|(quote, _)| quote.clone()).collect();
        let redo = Redo::new(Purpose::Again { item }, wanted, true);
        let again = Again::new(redo.id.clone(), said, attachments, quotes);
        live.redo = Some(redo);
        self.change_drafts(session, |drafts| drafts.again = Some(again));
        self.look_back(session);
    }

    fn begin_undo(&mut self, session: &str) {
        self.open(session);
        if self.is_rewinding(session) || self.is_removing(session) || self.is_cleared(session) {
            return;
        }
        self.leave_redo(session);
        let has_worktree = self.has_worktree(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(rewind) = &live.rewind else {
            return;
        };
        let wanted = rewind.moment.clone().filter(|_| has_worktree);
        live.redo = Some(Redo::new(Purpose::Undo, wanted, rewind.files));
        live.keep_problem = None;
        self.look_back(session);
    }

    /// Something else takes its place. The composer goes back to the message there was.
    pub(super) fn leave_redo(&mut self, session: &str) {
        if self.end_redo(session) {
            let again = self.change_drafts(session, Drafts::end_again);
            let files = again.map_or_else(Vec::new, |again| again.attachments);
            self.discard_unsent(session, files);
        }
    }

    /// The same, but what the user changed goes after the message there was.
    pub(super) fn lose_redo(&mut self, session: &str) {
        if self.end_redo(session) {
            let left = self.change_drafts(session, Drafts::lose_again);
            self.discard_unsent(session, left.files);
            if !left.quotes.is_empty() {
                self.keep_quotes(session, left.quotes);
                // Before the drafts, which go on without them.
                self.save_workspace();
            }
        }
    }

    fn end_redo(&mut self, session: &str) -> bool {
        let redo = self
            .lives
            .get_mut(session)
            .and_then(|live| live.redo.take());
        redo.is_some()
    }

    /// The session is about to start over with what is in that field.
    pub(super) fn prepares(&mut self, session: &str, redo: &str) -> bool {
        self.redo_mut(session).is_some_and(|other| other.id == redo)
    }

    fn has_worktree(&self, session: &str) -> bool {
        self.workspace
            .session(session)
            .is_some_and(|entry| matches!(entry.place, Place::Worktree(_)))
    }

    pub(super) fn around(&self, session: &str) -> Around {
        let shared = self.has_worktree(session) && self.sharing(session).next().is_some();
        let live = self.lives.get(session);
        Around {
            shared,
            leftover: leftovers::may_remain(session),
            pushing: live.is_some_and(|live| live.publish.pushing),
        }
    }

    /// Finds out what taking the files back would do now. While the agent works that changes all
    /// the time, so it is done after the agent was stopped.
    pub(super) fn look_back(&mut self, session: &str) {
        let (around, folder) = (self.around(session), self.folder(session));
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let idle = live.activity() == Activity::Idle;
        let Some(redo) = live.redo.as_mut().filter(|redo| !redo.runs) else {
            return;
        };
        redo.looks += 1;
        redo.plan = None;
        let (Some(folder), Some(wanted)) = (folder, redo.wanted.clone()) else {
            return;
        };
        if !idle || !redo.files {
            return;
        }
        let (id, looks) = (redo.id.clone(), redo.looks);
        let owner = session.to_owned();
        rewind::look(folder, wanted, around, move |plan| {
            with(|state| {
                if let Some(redo) = state.redo_mut(&owner)
                    && redo.id == id
                    && redo.looks == looks
                {
                    redo.plan = Some(plan);
                }
            });
            refresh_soon();
        });
    }

    /// The same, once all is here that comes from the screen to go with the message.
    pub(super) fn redo_with_files(&mut self, at: ScreenId, session: &str, said: Said) {
        if self.can_redo(session)
            && let Some(live) = self.lives.get_mut(session)
        {
            let awaits = live.coming_from(at);
            if let Some(redo) = &mut live.redo
                && !matches!(redo.purpose, Purpose::Undo)
                && !awaits.is_empty()
            {
                redo.held = Some((said, awaits));
                return;
            }
        }
        self.redo(session, said);
    }

    /// Does what was prepared: takes the session back and says that, or undoes it.
    pub(super) fn redo(&mut self, session: &str, said: Said) {
        if !self.can_redo(session) {
            return;
        }
        let is_written = self.is_written(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let drafts = self.drafts.get(session);
        let has_files = drafts.is_some_and(|drafts| !drafts.attachments().is_empty());
        let again = drafts.and_then(|drafts| drafts.again.as_ref());
        let has_quotes = again.is_some_and(|again| !again.quotes.is_empty());
        let says = !said.text.is_empty() || has_files || has_quotes;
        let Some(redo) = &mut live.redo else {
            return;
        };
        let undoes = matches!(redo.purpose, Purpose::Undo);
        if !undoes && !says {
            return;
        }
        if is_written {
            // Also without the files, which are saved as they are then.
            redo.problem = Some(tr!("rewind-still-writes"));
            return;
        }
        let lock = if redo.files {
            match rewind::lock(&mut self.rewind_lock, self.store.root()) {
                Ok(lock) => Some(lock),
                Err(problem) => {
                    redo.problem = Some(problem);
                    return;
                }
            }
        } else {
            None
        };
        // From here on the folder is not free for others. What is in it already is looked for below,
        // in the same go, so that nothing comes in between.
        redo.runs = true;
        redo.problem = None;
        self.drop_limit(session);
        let agents = self.halt(session);
        let operations = if lock.is_some() {
            self.stop_around(session)
        } else {
            Vec::new()
        };
        let Some(job) = self.job(session, agents, operations, lock) else {
            self.redo_ended(session, Outcome::Refused(tr!("rewind-unrecorded")), said);
            return;
        };
        if let Some(live) = self.lives.get_mut(session) {
            // Nothing else begins until it is over.
            live.working_since = Some(now());
        }
        let owner = session.to_owned();
        rewind::begin(job, move |outcome| {
            with(|state| state.redo_ended(&owner, outcome, said));
            refresh_soon();
        });
    }

    /// Stops the agent and those that work for it, for good and with all that they run, as that may
    /// change the files. Returns the threads that wait for their ends.
    pub(super) fn halt(&mut self, session: &str) -> Vec<JoinHandle<()>> {
        self.stir(session);
        let Some(live) = self.lives.get_mut(session) else {
            return Vec::new();
        };
        let talks = live.errands.talks.values_mut();
        let exchanges = talks.map(|talk| &mut talk.exchange);
        let endings: Vec<JoinHandle<()>> = exchanges
            .chain([&mut live.exchange])
            .filter_map(|exchange| {
                exchange.force_end_agent();
                exchange.take_ending()
            })
            .collect();
        self.end_errands(session, errand::State::Stopped);
        let Some(live) = self.lives.get_mut(session) else {
            return Vec::new();
        };
        if live.preparing.take().is_some() {
            let waiting = std::mem::take(&mut live.waiting);
            live.keep_unheard(waiting);
        }
        self.end_turn(session, Some(Notice::Interrupted), None);
        endings
    }

    fn job(
        &self,
        session: &str,
        agents: Vec<JoinHandle<()>>,
        operations: Vec<Stopping>,
        lock: Option<Arc<SharedLock>>,
    ) -> Option<Job> {
        let live = self.lives.get(session)?;
        let redo = live.redo.as_ref()?;
        let entry = self.workspace.session(session)?;
        let files = match (&redo.wanted, lock) {
            (Some(wanted), Some(lock)) => Some(Files {
                wanted: wanted.clone(),
                around: self.around(session),
                shown: redo.plan.clone().and_then(Result::ok),
                lock,
            }),
            _ => None,
        };
        let (trial, record, undoes) = match &redo.purpose {
            Purpose::Again { item } => {
                let at = live.exchange.timeline.cut_for(*item);
                let trial = match &live.exchange.timeline.point(*item)?.origin {
                    Origin::Start => None,
                    Origin::After(cut) => Some(cut.clone()),
                };
                let record = Rewind {
                    stage: Stage::Begun,
                    at,
                    items: live.exchange.timeline.items()[at..].to_vec(),
                    talk: entry.talk(),
                    moment: None,
                    files: false,
                    kept: None,
                };
                (trial, record, false)
            }
            Purpose::Undo => (None, live.rewind.clone()?, true),
        };
        Some(Job {
            session: session.to_owned(),
            folder: self.folder(session)?,
            store: self.store.clone(),
            talks_to: self.agent_of(session)?,
            agents,
            operations,
            trial,
            files,
            saves: self.has_worktree(session),
            undoes,
            record,
            old: live.rewind.clone(),
        })
    }

    fn redo_ended(&mut self, session: &str, outcome: Outcome, said: Said) {
        self.take_outcome(session, outcome, said);
        self.begin_what_waited();
    }

    fn take_outcome(&mut self, session: &str, outcome: Outcome, said: Said) {
        let Some(live) = self.lives.get_mut(session) else {
            // Deleted meanwhile.
            report_error("remove a conversation", self.store.remove_session(session));
            return;
        };
        live.working_since = None;
        let Some(redo) = &mut live.redo else {
            return;
        };
        redo.runs = false;
        match outcome {
            Outcome::Differs(plan) => {
                let was_shown = redo.plan.is_some();
                redo.plan = Some(Ok(*plan));
                redo.looks += 1;
                redo.problem = Some(if was_shown {
                    tr!("rewind-differs")
                } else {
                    tr!("rewind-look-first")
                });
            }
            Outcome::Refused(problem) => {
                self.look_back(session);
                if let Some(redo) = self.redo_mut(session) {
                    redo.problem = Some(problem);
                }
            }
            Outcome::Stuck(record, problem) => {
                redo.plan = Some(Err(problem));
                live.rewind = Some(*record);
                if let Some(entry) = self.workspace.session_mut(session) {
                    entry.stop_halfway(Halfway::Begun);
                }
            }
            Outcome::Done(record, copy) => self.follow(session, *record, copy, said),
        }
        self.read_branches();
        self.read_publish(session);
        self.save_workspace();
    }

    /// The files are there; now the conversation.
    pub(super) fn follow(
        &mut self,
        session: &str,
        mut record: Rewind,
        copy: Option<String>,
        said: Said,
    ) {
        let (Some(live), Some(entry)) = (
            self.lives.get_mut(session),
            self.workspace.session_mut(session),
        ) else {
            return;
        };
        let Some(redo) = live.redo.take() else {
            return;
        };
        live.epoch += 1;
        live.unheard.clear();
        (live.began, live.ended, live.before) = (None, None, None);
        live.spent = Tally::default();
        live.exchange.context = None;
        self.screens.cut(session, record.at);
        entry.queue.hold();
        if let Some(watch) = &mut entry.watch {
            watch.rewind();
        }
        let again = match redo.purpose {
            Purpose::Again { item } => {
                let origin = live
                    .exchange
                    .timeline
                    .point(item)
                    .map(|point| point.origin.clone());
                match (origin.unwrap_or(Origin::Start), copy) {
                    (Origin::After(cut), Some(copy)) => entry.talk_copied(copy, cut.at),
                    (origin, _) => entry.talk_from(origin),
                }
                let mark = vec![Item::Notice(Notice::Redone)];
                live.exchange.timeline.replace_from(record.at, mark);
                true
            }
            Purpose::Undo => {
                live.exchange
                    .timeline
                    .replace_from(record.at, std::mem::take(&mut record.items));
                let end = live.exchange.timeline.items().len();
                entry.return_to(record.talk.clone(), end);
                false
            }
        };
        for screen in self.screens.iter_mut() {
            if screen.changes.turn_in(session).is_some() {
                screen.changes.leave_turn();
            }
        }
        self.save_items(session);
        self.save_workspace();
        // Last: until then the next launch says that this was not finished.
        if again {
            record.stage = Stage::Done;
            report_error("save an undo", self.store.save_rewind(session, &record));
            if let Some(live) = self.lives.get_mut(session) {
                live.rewind = Some(record);
            }
            let (files, quotes) =
                self.change_drafts(session, |drafts| drafts.end_again_with(&said));
            let (said, quotes) = message_with(said, &[], &quotes);
            self.note_said(session);
            self.say_as_user(session, said, (files, quotes), &[]);
            self.save_drafts(session);
        } else {
            report_error("forget an undo", self.store.remove_rewind(session));
            if let Some(live) = self.lives.get_mut(session) {
                live.rewind = None;
            }
            if let Some(folder) = self.folder(session) {
                rewind::release(folder, session.to_owned(), false);
            }
        }
        self.drop_errands(session);
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.halfway = None;
        }
        self.read_changes_of(session);
    }

    /// Goes on with what waited for files to be read.
    pub(super) fn go_on_with_redo(&mut self, session: &str) {
        let waits = self.lives.get(session).is_some_and(|live| {
            let held = live.redo.as_ref().and_then(|redo| redo.held.as_ref());
            held.is_some_and(|(_, awaits)| live.awaits(awaits))
        });
        if waits {
            return;
        }
        let held = self.redo_mut(session).and_then(|redo| redo.held.take());
        if let Some((said, _)) = held {
            self.redo(session, said);
        }
    }

    /// What the next message to an idle agent comes after, if that is known for certain.
    pub(super) fn origin(&self, session: &str) -> Option<Origin> {
        let live = self.lives.get(session)?;
        if !live.unheard.is_empty() {
            return None;
        }
        self.workspace.session(session)?.origin()
    }

    /// The message that began the turn can be started over from.
    pub(super) fn mark(&mut self, session: &str, moment: Option<Moment>) {
        if let Some(live) = self.lives.get_mut(session)
            && let Some((item, origin)) = live.asked.take()
        {
            live.exchange
                .timeline
                .set_point(item, Point { origin, moment });
        }
    }
}

impl Live {
    /// The conversation has the file, or gets it back with an undo.
    pub(super) fn has_sent(&self, path: &Path) -> bool {
        let undone = self.rewind.as_ref().map_or(&[][..], |rewind| &rewind.items);
        sent_files(self.exchange.timeline.items().iter().chain(undone)).any(|sent| sent == path)
    }
}

pub(super) fn sent_files<'a>(
    items: impl Iterator<Item = &'a Item>,
) -> impl Iterator<Item = &'a PathBuf> {
    sent(items).map(|file| &file.path)
}

/// What went with the messages of the user.
pub(super) fn sent<'a>(
    items: impl Iterator<Item = &'a Item>,
) -> impl Iterator<Item = &'a Attachment> {
    items
        .filter_map(|item| match item {
            Item::User { attachments, .. } => Some(attachments),
            _ => None,
        })
        .flatten()
}

#[cfg(test)]
mod tests {
    use redshift_agent::{Event, Last, Launch, Role, Trouble, TurnEnd, agent};
    use redshift_core::agent::AgentId;
    use redshift_core::queue::Queued;
    use redshift_core::rewind::Cut;
    use redshift_core::workspace::{Mode, Worktree};
    use redshift_protocol::contract::SessionProgress;

    use super::super::removal::Removal;
    use super::super::screen::ScreenId;
    use super::super::testing::with_sessions;
    use super::*;
    use crate::agent::{Prompt, testing::running};
    use crate::process::testing::idle;
    use crate::work::Prepared;

    fn moment() -> Moment {
        Moment {
            head: String::new(),
            branch: None,
            index: String::new(),
            tree: String::new(),
            rules: String::new(),
        }
    }

    /// The user prepares to start over from a message of "a", with its files.
    fn prepare(state: &mut State, purpose: Purpose) {
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::user("old"));
        live.redo = Some(Redo::new(purpose, Some(moment()), true));
    }

    fn redo_of(state: &mut State) -> &mut Redo {
        state.lives.get_mut("a").unwrap().redo.as_mut().unwrap()
    }

    /// What the screen is told: whether a message can be sent, and what is prepared be done.
    fn shown(state: &State) -> (bool, Option<bool>) {
        let chat = state.chat(state.screens.get(ScreenId::WINDOW).unwrap());
        (chat.takes_message, chat.redo.map(|redo| redo.can_do))
    }

    #[test]
    fn why_files_cannot_be_taken_back_hides_nothing() {
        let (mut state, data) = with_sessions();
        prepare(&mut state, Purpose::Undo);
        let problem = |state: &State| {
            let chat = state.chat(state.screens.get(ScreenId::WINDOW).unwrap());
            chat.redo.unwrap().problem.unwrap()
        };
        redo_of(&mut state).problem = Some("put\u{202E}".into());
        assert_eq!(problem(&state), "put⟨U+202E⟩");
        redo_of(&mut state).plan = Some(Err("looked\u{202E}".into()));
        assert_eq!(problem(&state), "looked⟨U+202E⟩");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_message_is_taken_unless_nothing_could_become_of_it() {
        let (mut state, data) = with_sessions();
        assert_eq!(shown(&state), (true, None));
        let entry = state.workspace.session_mut("a").unwrap();
        entry.halfway = Some(Halfway::Begun);
        assert_eq!(shown(&state), (false, None), "files were left in between");
        let entry = state.workspace.session_mut("a").unwrap();
        entry.halfway = None;
        entry.agent = AgentId::Unknown("other".into());
        assert_eq!(shown(&state), (false, None), "nobody is there");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_message_waits_where_the_conversation_is_lost() {
        let (mut state, data) = with_sessions();
        state.lose_talk("a");
        assert!(!state.can_hear("a"));
        assert_eq!(shown(&state), (true, None));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_turn_that_did_not_begin_leaves_where_the_conversation_is_cut() {
        let (mut state, data) = with_sessions();
        let cut = |at: &str| {
            Some(Origin::After(Cut {
                conversation: "t".into(),
                at: at.into(),
            }))
        };
        let end = |state: &mut State, last| {
            state.turn_asked("a");
            let during = state.workspace.session("a").unwrap();
            assert_eq!(during.last, None, "not certain, also after a crash");
            let how = TurnEnd::Failed("no".into());
            state.happened("a", Event::TurnEnded { how, last });
            state.workspace.session("a").unwrap().origin()
        };
        let entry = state.workspace.session_mut("a").unwrap();
        entry.talk_copied("t".into(), "u1".into());
        assert_eq!(end(&mut state, Last::AsBefore), cut("u1"));
        assert_eq!(end(&mut state, Last::At("u2".into())), cut("u2"));
        assert_eq!(end(&mut state, Last::Unknown), None, "not an older one");
        assert_eq!(end(&mut state, Last::AsBefore), None, "nor later");

        // Its copy has no turn yet.
        let entry = state.workspace.session_mut("a").unwrap();
        entry.talk_from(cut("u1").unwrap());
        assert_eq!(end(&mut state, Last::AsBefore), cut("u1"));
        std::fs::remove_dir_all(data).unwrap();
    }

    /// An agent of "a", which did not say yet that it can be talked to.
    fn with_agent(state: &mut State, id: &AgentId) {
        let launch = Launch {
            conversation: Some("t".into()),
            resume: true,
            cut: None,
            mode: Mode::Ask,
            model: None,
            effort: None,
            bot: None,
            role: Role::Errand,
        };
        let host = crate::agent::host(&std::env::temp_dir()).unwrap();
        let mut connection = agent(id).unwrap().launch(&launch, &host).connection;
        connection.start();
        let live = state.lives.get_mut("a").unwrap();
        live.working_since = Some(0);
        live.exchange.agent = Some(running(idle(), connection));
    }

    #[test]
    fn an_agent_that_breaks_leaves_the_conversation_only_if_it_heard_nothing() {
        let (mut state, data) = with_sessions();
        let last = |state: &State| state.workspace.session("a").unwrap().last.clone();
        let refused = Trouble::Refused("no".into());
        let kept = Some("u1".to_owned());
        for (id, trouble, expected) in [
            (AgentId::Codex, &refused, &kept),
            (AgentId::Antigravity, &refused, &kept),
            (AgentId::ClaudeCode, &refused, &None),
            (AgentId::Codex, &Trouble::NoConversation, &None),
        ] {
            let entry = state.workspace.session_mut("a").unwrap();
            entry.talk_copied("t".into(), "u1".into());
            state.turn_asked("a");
            with_agent(&mut state, &id);
            state.tell_agent("a", None, |agent| {
                agent.say(&[Prompt {
                    material: None,
                    text: "Go".into(),
                    images: Vec::new(),
                }])
            });
            state.happened("a", Event::Broken(trouble.clone()));
            assert_eq!(&last(&state), expected, "{id:?}: {trouble:?}");
        }
        with_agent(&mut state, &AgentId::ClaudeCode);
        let live = state.lives.get("a").unwrap();
        let running = live.exchange.agent.as_ref().unwrap();
        assert!(running.is_as_before(&Trouble::Missing), "it never ran");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn where_a_turn_that_was_cut_off_began_is_not_taken_for_a_later_one() {
        let (mut state, data) = with_sessions();
        let entry = state.workspace.session_mut("a").unwrap();
        entry.talk_copied("t".into(), "u1".into());
        state.turn_asked("a");
        with_agent(&mut state, &AgentId::Codex);
        state.happened("a", Event::TurnStarted);
        state.lose_agent("a", Notice::failed("gone".into()));
        // This one began without being asked for.
        with_agent(&mut state, &AgentId::Codex);
        state.happened("a", Event::TurnStarted);
        let (how, last) = (TurnEnd::Interrupted, Last::AsBefore);
        state.happened("a", Event::TurnEnded { how, last });
        assert_eq!(state.workspace.session("a").unwrap().last, None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn nothing_is_done_before_it_can_be() {
        for undoes in [true, false] {
            let (mut state, data) = with_sessions();
            let purpose = if undoes {
                Purpose::Undo
            } else {
                Purpose::Again { item: 0 }
            };
            prepare(&mut state, purpose);
            assert_eq!(shown(&state), (false, Some(false)), "it is looked at");
            state.redo("a", Said::new("new", Vec::new()));
            assert!(!redo_of(&mut state).runs);

            redo_of(&mut state).plan = Some(Err("no".into()));
            assert_eq!(shown(&state), (false, Some(false)), "it cannot be");

            redo_of(&mut state).files = false;
            assert_eq!(shown(&state), (true, Some(true)), "only the conversation");
            state.removals.push(Removal::begun("a"));
            assert_eq!(shown(&state), (false, Some(false)), "the session goes");
            state.redo("a", Said::new("new", Vec::new()));
            assert!(!redo_of(&mut state).runs);
            state.removals.clear();

            let redo = redo_of(&mut state);
            (redo.files, redo.plan) = (true, None);
            state.lives.get_mut("a").unwrap().working_since = Some(1);
            assert_eq!(shown(&state), (true, Some(true)), "the agent stops first");
            redo_of(&mut state).runs = true;
            assert_eq!(shown(&state), (false, Some(false)), "it is being done");
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    #[test]
    fn a_message_of_the_queue_stays_until_it_can_be_said() {
        let (mut state, data) = with_sessions();
        let queue = &mut state.workspace.session_mut("a").unwrap().queue;
        queue.push(Queued {
            id: "q".into(),
            text: "Next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        let can_send = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let next = state.menus(screen).selected.unwrap().next_queued;
            assert_eq!(next.is_some(), state.chat(screen).can_send_queued);
            next.is_some()
        };
        assert!(can_send(&state));
        let entry = state.workspace.session_mut("a").unwrap();
        entry.halfway = Some(Halfway::Begun);
        assert!(!can_send(&state));
        let action = Action::SendQueued {
            session: "a".into(),
            id: "q".into(),
            denies: Vec::new(),
        };
        state.perform(ScreenId::WINDOW, action);
        let queue = &state.workspace.session("a").unwrap().queue;
        assert_eq!(queue.items().len(), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// Has the lock until its input is closed.
    fn git_of_an_earlier_host(state: &State) -> std::process::Child {
        let root = state.store.root();
        redshift_os::files::make_folders(root).unwrap();
        let lock = SharedLock::try_take(&root.join("rewind.lock")).unwrap();
        let mut git = std::process::Command::new("/bin/cat");
        Arc::new(lock.unwrap())
            .share(&mut git)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn what_is_not_finished_is_not_left_while_an_earlier_git_writes() {
        let (mut state, data) = with_sessions();
        let mut git = git_of_an_earlier_host(&state);
        let entry = state.workspace.session_mut("a").unwrap();
        entry.halfway = Some(Halfway::Begun);
        let keep = |state: &mut State| {
            let session = "a".into();
            state.perform(ScreenId::WINDOW, Action::KeepUnfinished { session });
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            state.chat(screen).unfinished.map(|it| it.text)
        };
        let text = keep(&mut state).unwrap();
        assert!(text.ends_with(&tr!("rewind-still-writes")), "{text}");
        assert!(state.is_closed("a"));

        drop(git.stdin.take());
        git.wait().unwrap();
        assert_eq!(keep(&mut state), None);
        assert!(!state.is_closed("a"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn files_wait_for_a_git_of_an_earlier_host() {
        let (mut state, data) = with_sessions();
        prepare(&mut state, Purpose::Undo);
        let mut git = git_of_an_earlier_host(&state);
        let allow = |state: &mut State| {
            let entry = state.workspace.session_mut("a").unwrap();
            entry.halfway = Some(Halfway::Begun);
            let talk = entry.talk();
            let live = state.lives.get_mut("a").unwrap();
            live.rewind = Some(Rewind {
                stage: Stage::Begun,
                at: 0,
                items: Vec::new(),
                talk,
                moment: Some(moment()),
                files: true,
                kept: None,
            });
            let plan = Plan::testing(moment());
            live.redo.as_mut().unwrap().plan = Some(Ok(plan));
        };
        allow(&mut state);
        state.redo("a", Said::default());
        let redo = redo_of(&mut state);
        assert!(!redo.runs);
        assert_eq!(redo.problem, Some(tr!("rewind-still-writes")));

        drop(git.stdin.take());
        git.wait().unwrap();
        state.redo("a", Said::default());
        let redo = redo_of(&mut state);
        assert!(redo.runs && redo.problem.is_none());
        assert!(state.store.root().join("rewind.lock").exists());
        std::fs::remove_dir_all(data).unwrap();
    }

    fn place(state: &mut State, session: &str, root: &Path) {
        state.workspace.session_mut(session).unwrap().place = Place::Worktree(Worktree {
            root: root.to_owned(),
            folder: root.to_owned(),
            branch: session.into(),
            base: String::new(),
            base_branch: None,
        });
    }

    /// "a" has a worktree and can start over from its first message, with the files. "b" and "c" are
    /// to get worktrees of their own. There is a link to the folder of "a".
    fn about_to_start_over() -> (State, PathBuf) {
        let (mut state, data) = with_sessions();
        std::os::unix::fs::symlink(data.join("shop"), data.join("link")).unwrap();
        place(&mut state, "a", &data.join("shop"));
        for session in ["b", "c"] {
            state.workspace.session_mut(session).unwrap().place = Place::NewWorktree;
        }
        prepare(&mut state, Purpose::Again { item: 0 });
        let point = Point {
            origin: Origin::Start,
            moment: Some(moment()),
        };
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.set_point(0, point);
        redo_of(&mut state).plan = Some(Ok(Plan::testing(moment())));
        (state, data)
    }

    fn record(state: &State) -> Box<Rewind> {
        Box::new(Rewind {
            stage: Stage::Begun,
            at: 0,
            items: Vec::new(),
            talk: state.workspace.session("a").unwrap().talk(),
            moment: Some(moment()),
            files: true,
            kept: None,
        })
    }

    #[test]
    fn a_turn_waits_while_files_go_back_for_another_session() {
        type End = fn(&State) -> Outcome;
        let ends: [(End, bool); 3] = [
            (|state| Outcome::Done(record(state), None), false),
            (|_| Outcome::Refused("no".into()), false),
            (|state| Outcome::Stuck(record(state), "no".into()), true),
        ];
        for (outcome, is_left_halfway) in ends {
            let (mut state, data) = about_to_start_over();
            let said = Said::new("new", Vec::new());
            state.redo("a", said.clone());
            assert!(redo_of(&mut state).runs);
            place(&mut state, "b", &data.join("link"));
            std::fs::create_dir(data.join("other")).unwrap();
            place(&mut state, "c", &data.join("other"));
            say(&mut state, "b");
            say(&mut state, "c");
            assert_eq!(waits(&state, "b"), Some(true));
            assert_eq!(waits(&state, "c"), Some(false), "another folder");
            assert!(!state.can_delete("b") && state.cannot_run("b").is_some());
            state.select(ScreenId::WINDOW, "b");
            let chat = state.chat(state.screens.get(ScreenId::WINDOW).unwrap());
            assert_eq!(chat.progress, SessionProgress::Written { process: None });

            let outcome = outcome(&state);
            let is_done = matches!(outcome, Outcome::Done(..));
            state.redo_ended("a", outcome, said);
            assert_eq!(waits(&state, "b"), Some(false), "it goes on by itself");
            assert_eq!(state.lives["b"].waiting.len(), 1);
            let own = is_done.then_some(false);
            assert_eq!(waits(&state, "a"), own, "it does not wait for itself");
            assert_eq!(state.is_unfinished("a"), is_left_halfway);
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    /// Whoever comes first has the folder: what is there when that is decided keeps the files from
    /// going back, and what comes after that waits. Both are told by the same call.
    #[test]
    fn nobody_comes_between_the_decision_and_the_files() {
        let (mut state, data) = about_to_start_over();
        assert!(!state.around("a").shared);
        place(&mut state, "b", &data.join("link"));
        assert!(state.around("a").shared, "by a link too");
        assert!(!state.is_written("b"));

        // Gets its place while it is being prepared.
        let entry = state.workspace.session_mut("b").unwrap();
        entry.place = Place::NewWorktree;
        assert!(!state.around("a").shared);
        say(&mut state, "b");
        let serial = state.lives["b"].preparing.as_ref().unwrap().serial;
        state.redo("a", Said::new("new", Vec::new()));
        assert!(redo_of(&mut state).runs);
        let prepared = Prepared {
            place: Some(Place::Folder),
            ..Prepared::default()
        };
        state.prepared("b", serial, data.join("shop"), "b", prepared);
        assert_eq!(waits(&state, "b"), Some(true));
        assert_eq!(state.lives["b"].waiting.len(), 1, "its agent heard nothing");
        std::fs::remove_dir_all(data).unwrap();
    }

    /// "a" was left halfway by a host that was killed, and its Git goes on. The folder of "b" is the
    /// same by a link, and "c" works elsewhere.
    fn with_writer() -> (State, PathBuf, std::process::Child) {
        let (mut state, data) = with_sessions();
        let git = git_of_an_earlier_host(&state);
        std::os::unix::fs::symlink(data.join("shop"), data.join("link")).unwrap();
        for (session, name) in [("b", "link"), ("c", "other")] {
            std::fs::create_dir_all(data.join(name)).unwrap();
            place(&mut state, session, &data.join(name));
        }
        let entry = state.workspace.session_mut("a").unwrap();
        entry.stop_halfway(Halfway::Begun);
        state.find_writer();
        (state, data, git)
    }

    fn end(mut git: std::process::Child, kills: bool) {
        if kills {
            git.kill().unwrap();
        }
        drop(git.stdin.take());
        git.wait().unwrap();
    }

    fn say(state: &mut State, session: &str) {
        let said = Said::new("Go", Vec::new());
        state.say_as_user(session, said, Default::default(), &[]);
    }

    fn waits(state: &State, session: &str) -> Option<bool> {
        let preparing = state.lives[session].preparing.as_ref();
        preparing.map(|preparing| preparing.waits)
    }

    #[test]
    fn a_turn_waits_for_a_git_of_an_earlier_host_in_the_same_folder() {
        for kills in [false, true] {
            let (mut state, data, git) = with_writer();
            say(&mut state, "b");
            say(&mut state, "c");
            assert_eq!(waits(&state, "b"), Some(true), "the folder is the same");
            assert_eq!(waits(&state, "c"), Some(false), "another folder");
            say(&mut state, "b");
            state.select(ScreenId::WINDOW, "b");
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let process = Some(git.id());
            let progress = SessionProgress::Written { process };
            assert_eq!(state.chat(screen).progress, progress);
            assert!(!state.look_at_writer(), "it still writes");
            assert_eq!(waits(&state, "b"), Some(true));

            end(git, kills);
            assert!(state.look_at_writer());
            assert_eq!(waits(&state, "b"), Some(false), "it goes on by itself");
            assert_eq!(state.lives["b"].waiting.len(), 2, "nothing is lost");
            assert!(state.is_unfinished("a"), "the user decides about that one");
            assert!(state.store.root().join("rewind.lock").exists());
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    #[test]
    fn a_turn_that_waits_for_a_git_can_be_stopped() {
        let (mut state, data, git) = with_writer();
        say(&mut state, "b");
        state.stop("b");
        assert_eq!(waits(&state, "b"), None);
        assert_eq!(state.lives["b"].unheard.len(), 1, "the next message has it");
        end(git, false);
        assert!(state.look_at_writer());
        assert_eq!(waits(&state, "b"), None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn nothing_else_begins_where_a_git_of_an_earlier_host_writes() {
        let (mut state, data, git) = with_writer();
        let can = |state: &State, session: &str| {
            let rest = state.is_at_rest(session);
            let run = state.cannot_run(session).is_none();
            [state.can_delete(session), rest, run]
        };
        assert_eq!(can(&state, "a"), [false; 3]);
        assert_eq!(can(&state, "b"), [false; 3]);
        assert_eq!(can(&state, "c"), [true; 3]);

        // Not even the conversation alone, as what the folder is then would be saved.
        let live = state.lives.get_mut("b").unwrap();
        live.exchange.timeline.push(Item::user("old"));
        live.redo = Some(Redo::new(Purpose::Again { item: 0 }, None, false));
        state.redo("b", Said::new("new", Vec::new()));
        let redo = state.lives["b"].redo.as_ref().unwrap();
        assert!(!redo.runs);
        assert_eq!(redo.problem, Some(tr!("rewind-still-writes")));

        end(git, false);
        assert!(state.look_at_writer());
        let redo = state.lives.get_mut("b").unwrap().redo.take().unwrap();
        assert_eq!(redo.problem, None, "it can be tried again");
        let until_decided = [true, true, false];
        assert_eq!(can(&state, "b"), until_decided, "no command beside \"a\"");
        state.workspace.session_mut("a").unwrap().halfway = None;
        assert_eq!(can(&state, "b"), [true; 3]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn nothing_waits_if_no_git_of_an_earlier_host_is_left() {
        let (mut state, data, git) = with_writer();
        end(git, true);
        (state.writer, state.rewind_lock) = (None, None);
        state.find_writer();
        assert!(state.writer.is_none());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn files_are_left_when_the_lock_cannot_be_made() {
        let (mut state, data) = with_sessions();
        prepare(&mut state, Purpose::Undo);
        std::fs::create_dir_all(state.store.root().join("rewind.lock")).unwrap();
        redo_of(&mut state).plan = Some(Ok(Plan::testing(moment())));
        state.redo("a", Said::default());
        let redo = redo_of(&mut state);
        assert!(!redo.runs && redo.problem.is_some());
        std::fs::remove_dir_all(data).unwrap();
    }
}

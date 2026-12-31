// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Starting over from a message, and undoing that once. Until the user sends the message, only
//! what the composer shows is another; the conversation and the files follow together.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use redshift_agent::Agent;
use redshift_core::draft::{Again, Drafts};
use redshift_core::errand::{self, Said};
use redshift_core::id::new_id;
use redshift_core::rewind::{Halfway, Moment, Origin, Point, Rewind, Stage, overlap};
use redshift_core::spent::Tally;
use redshift_core::timeline::{Item, Notice};
use redshift_core::workspace::{Activity, Place, Session};

use super::{State, now, refresh_soon, report_error, with, worktree_of};
use crate::agent::Running;
use crate::leftovers;
use crate::operation::Stopping;
use crate::rewind::{self, Around, Files, Job, Outcome, Plan};
use redshift_protocol::contract::Action;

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
    /// What to go on with when files were read to attach.
    held: Option<Said>,
}

pub(crate) enum Purpose {
    Again {
        /// The position of the message. What is written in its place is in [`Drafts::again`].
        item: usize,
    },
    Undo,
}

impl Redo {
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

impl State {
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
            ..
        }) = live.exchange.timeline.items().get(item)
        else {
            return;
        };
        let said = Said {
            text: text.clone(),
            mentions: mentions.clone(),
        };
        let attachments = attachments.clone();
        let redo = Redo::new(Purpose::Again { item }, wanted, true);
        let again = Again::new(redo.id.clone(), said, attachments);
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
            let files = self.change_drafts(session, Drafts::lose_again);
            self.discard_unsent(session, files);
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
        let root = self
            .workspace
            .session(session)
            .and_then(|entry| worktree_of(&entry.place))
            .map(|worktree| worktree.root);
        let shared = root.is_some_and(|root| {
            self.workspace.sessions.iter().any(|other| {
                other.id != session
                    && other.place != Place::NewWorktree
                    && self
                        .workspace
                        .folder_of(other)
                        .is_some_and(|folder| overlap(&root, folder))
            })
        });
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

    /// Does what was prepared: takes the session back and says that, or undoes it.
    pub(super) fn redo(&mut self, session: &str, said: Said) {
        if self.is_removing(session) {
            return;
        }
        let is_unfinished = self.is_unfinished(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let attaches = live.attaching > 0;
        let drafts = self.drafts.get(session);
        let has_files = drafts.is_some_and(|drafts| !drafts.attachments().is_empty());
        let says = !said.text.is_empty() || has_files || attaches;
        let works = live.activity() != Activity::Idle;
        let Some(redo) = live.redo.as_mut().filter(|redo| !redo.runs) else {
            return;
        };
        let undoes = matches!(redo.purpose, Purpose::Undo);
        if !undoes && (!says || is_unfinished) {
            return;
        }
        if !undoes && attaches {
            redo.held = Some(said);
            return;
        }
        let is_ready = !redo.files || works || matches!(redo.plan, Some(Ok(_)));
        if !is_ready {
            return;
        }
        redo.runs = true;
        redo.problem = None;
        let takes_files = redo.files;
        self.drop_limit(session);
        let agents = self.halt(session);
        let operations = if takes_files {
            self.stop_around(session)
        } else {
            Vec::new()
        };
        let Some(job) = self.job(session, agents, operations) else {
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
        let agents: Vec<Running> = exchanges
            .chain([&mut live.exchange])
            .filter_map(|exchange| exchange.agent.take())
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
        agents.into_iter().filter_map(Running::force_end).collect()
    }

    fn job(
        &self,
        session: &str,
        agents: Vec<JoinHandle<()>>,
        operations: Vec<Stopping>,
    ) -> Option<Job> {
        let live = self.lives.get(session)?;
        let redo = live.redo.as_ref()?;
        let entry = self.workspace.session(session)?;
        let files = match &redo.wanted {
            Some(wanted) if redo.files => Some(Files {
                wanted: wanted.clone(),
                around: self.around(session),
                shown: redo.plan.clone().and_then(Result::ok),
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
    fn follow(&mut self, session: &str, mut record: Rewind, copy: Option<String>, said: Said) {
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
            let again = self.change_drafts(session, |drafts| drafts.end_again_with(&said));
            self.say_as_user(session, said, again, &[]);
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
        if let Some(said) = self.redo_mut(session).and_then(|redo| redo.held.take()) {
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

impl super::Live {
    /// The conversation has the file, or gets it back with an undo.
    pub(super) fn has_sent(&self, path: &Path) -> bool {
        let undone = self.rewind.as_ref().map_or(&[][..], |rewind| &rewind.items);
        sent_files(self.exchange.timeline.items().iter().chain(undone)).any(|sent| sent == path)
    }
}

pub(super) fn sent_files<'a>(
    items: impl Iterator<Item = &'a Item>,
) -> impl Iterator<Item = &'a PathBuf> {
    items
        .filter_map(|item| match item {
            Item::User { attachments, .. } => Some(attachments),
            _ => None,
        })
        .flatten()
        .map(|file| &file.path)
}

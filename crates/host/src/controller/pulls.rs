// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Keeps how the pull requests of the sessions that nobody looks at are, for the sidebar. Nothing
//! else follows from it: neither a notification nor that a session wants attention.

use std::collections::{BTreeSet, HashMap};

use redshift_core::log;
use redshift_core::pull::{LastSeen, PullRef};
use redshift_core::watch::{Heard, Rounds};
use redshift_os::on_main;

use super::{State, now, refresh_soon, with};
use crate::github::{Trouble, gh};
use crate::pulls::{self, MOST};
use crate::snapshot::branch_of;

/// Bytes of an answer of GitHub that are read; a longer one is an error.
const MOST_BYTES: u64 = 1024 * 1024;

#[derive(Default)]
pub(super) struct Marks {
    /// By the host that is asked.
    pub(super) rounds: Rounds,
    reads: bool,
    /// When each pull request was asked about, by its address.
    asked: HashMap<String, i64>,
}

/// A pull request and how it was when GitHub was asked.
type Asked = (PullRef, Option<LastSeen>);

impl State {
    /// Asks about the next ones, if it is their turn and the user has the app before them.
    pub(super) fn read_pulls(&mut self) {
        if self.marks.reads || self.is_departing() || !self.screens.is_any_active() {
            return;
        }
        let Some((host, asked)) = self.next_pulls() else {
            return;
        };
        self.marks.reads = true;
        crate::work::spawn(move || {
            let pulls: Vec<PullRef> = asked.iter().map(|(pull, _)| pull.clone()).collect();
            let folder = std::env::temp_dir();
            let (found, heard) = pulls::read(&host, &pulls, &|args| gh(&folder, args, MOST_BYTES));
            on_main(move || {
                with(|state| state.pulls_read(&host, &asked, found, heard));
                refresh_soon();
            });
        });
    }

    /// The host whose turn it is, and those there that were not asked about for the longest time.
    fn next_pulls(&mut self) -> Option<(String, Vec<Asked>)> {
        let mut open = self.open_pulls();
        let addresses: BTreeSet<String> = open.iter().map(|(pull, _)| pull.url()).collect();
        self.marks.asked.retain(|url, _| addresses.contains(url));
        let hosts: BTreeSet<&str> = open.iter().map(|(pull, _)| pull.host.as_str()).collect();
        let hosts: Vec<&str> = hosts.into_iter().collect();
        let host = self.marks.rounds.next(&hosts, now())?;
        open.retain(|(pull, _)| pull.host == host);
        open.sort_by_cached_key(|(pull, _)| {
            let url = pull.url();
            (self.marks.asked.get(&url).copied(), url)
        });
        open.dedup_by_key(|(pull, _)| pull.url());
        open.truncate(MOST);
        for (pull, _) in &open {
            self.marks.asked.insert(pull.url(), now());
        }
        Some((host, open))
    }

    /// Of the sessions that are neither put away nor on a screen, where they are read more often.
    fn open_pulls(&self) -> Vec<Asked> {
        let sessions = self.workspace.sessions.iter().filter(|session| {
            !session.archived
                && session.snoozed_until.is_none()
                && !self.screens.is_shown(&session.id)
        });
        let pulls = sessions.filter_map(|session| {
            let branch = branch_of(&self.workspace, session, &self.branches)?;
            let (pull, seen) = session.pulls.last_seen_on(&branch)?;
            Some((pull.clone(), seen.cloned()))
        });
        pulls
            .filter(|(_, seen)| seen.as_ref().is_none_or(|seen| seen.state.is_open()))
            .collect()
    }

    fn pulls_read(
        &mut self,
        host: &str,
        asked: &[Asked],
        found: Result<Vec<Option<LastSeen>>, Trouble>,
        heard: Heard,
    ) {
        self.marks.reads = false;
        self.marks.rounds.heard(host, heard, now());
        if heard == Heard::Limit {
            self.watching.rounds.pause(now());
        }
        let found = found.unwrap_or_else(|trouble| {
            // What `gh` says may name the repository.
            let why = match trouble {
                Trouble::Missing => "there is no gh",
                Trouble::SignedOut => "nobody is signed in",
                Trouble::NoAnswer(_) if heard == Heard::Limit => "GitHub was asked too much",
                Trouble::NoAnswer(_) => "there is no answer",
            };
            log::could_not_for("ask about pull requests", why);
            Vec::new()
        });
        let mut is_new = false;
        for ((pull, before), seen) in asked.iter().zip(found) {
            let Some(seen) = seen else { continue };
            for session in &mut self.workspace.sessions {
                is_new |= session.pulls.see_after(pull, before.as_ref(), &seen);
            }
        }
        if is_new {
            self.save_workspace();
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::pull::PullState;
    use redshift_protocol::contract;

    use super::super::testing::with_sessions;
    use super::*;
    use crate::snapshot::sidebar::row;
    use redshift_core::sidebar::Heading;

    fn pull(number: u32) -> PullRef {
        PullRef {
            host: "github.com".into(),
            repository: "o/r".into(),
            number,
            branch: "work".into(),
        }
    }

    fn seen(state: PullState) -> LastSeen {
        let title = "Add zip".into();
        LastSeen { title, state }
    }

    /// Sessions "a", which is selected, "b" and "c", with pull requests 1, 2 and 3.
    fn with_pulls() -> (State, std::path::PathBuf) {
        let (mut state, data) = with_sessions();
        let folder = state.folder("a").unwrap();
        state.branches.insert(folder, "work".into());
        for (session, number) in [("a", 1), ("b", 2), ("c", 3)] {
            let entry = state.workspace.session_mut(session).unwrap();
            entry.pulls.remember(pull(number));
        }
        (state, data)
    }

    fn numbers(state: &State) -> Vec<u32> {
        let mut numbers: Vec<u32> = (state.open_pulls().iter())
            .map(|(pull, _)| pull.number)
            .collect();
        numbers.sort_unstable();
        numbers
    }

    fn hear(state: &mut State, asked: &[Asked], now: PullState) {
        let found = asked.iter().map(|_| Some(seen(now))).collect();
        state.pulls_read("github.com", asked, Ok(found), Heard::Answer);
    }

    fn mark(state: &State, session: &str) -> Option<contract::PullMark> {
        let screen = state.screens.iter().next().unwrap();
        row(&state.sidebar(screen), session).pull.clone()
    }

    #[test]
    fn only_what_can_change_unseen_is_asked_about() {
        let (mut state, data) = with_pulls();
        assert_eq!(
            numbers(&state),
            [2, 3],
            "the selected one is read by itself"
        );
        let entry = state.workspace.session_mut("b").unwrap();
        entry.snoozed_until = Some(now() + 60);
        assert_eq!(numbers(&state), [3]);
        let entry = state.workspace.session_mut("b").unwrap();
        entry.snoozed_until = None;
        entry.archived = true;
        assert_eq!(numbers(&state), [3]);
        let entry = state.workspace.session_mut("c").unwrap();
        entry.pulls.see(&pull(3), &seen(PullState::Draft));
        assert_eq!(numbers(&state), [3], "it can be merged");
        let entry = state.workspace.session_mut("c").unwrap();
        entry.pulls.see(&pull(3), &seen(PullState::Merged));
        assert_eq!(numbers(&state), Vec::<u32>::new());
        assert!(state.next_pulls().is_none());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_row_has_the_pull_request_of_its_branch() {
        let (mut state, data) = with_pulls();
        assert_eq!(mark(&state, "b"), None, "nothing is known of it");
        let hidden = LastSeen {
            title: "Add \u{202E}zip".into(),
            state: PullState::Open,
        };
        let entry = state.workspace.session_mut("c").unwrap();
        entry.pulls.see(&pull(3), &hidden);
        assert_eq!(mark(&state, "c").unwrap().title, "Add ⟨U+202E⟩zip");
        let (_, asked) = state.next_pulls().unwrap();
        hear(&mut state, &asked, PullState::Draft);
        let states = [
            (PullState::Draft, contract::PullState::Draft),
            (PullState::Open, contract::PullState::Open),
            (PullState::Closed, contract::PullState::Closed),
            (PullState::Merged, contract::PullState::Merged),
        ];
        for (now, shown) in states {
            let entry = state.workspace.session_mut("b").unwrap();
            entry.pulls.see(&pull(2), &seen(now));
            let mark = mark(&state, "b").unwrap();
            assert_eq!((mark.number, mark.title.as_str()), (2, "Add zip"));
            assert_eq!(mark.state, shown);
        }
        state.workspace.sidebar.open(Heading::Archived, true);
        let entry = state.workspace.session_mut("b").unwrap();
        entry.archived = true;
        assert!(mark(&state, "b").is_some(), "it stays as it was");
        let folder = state.folder("a").unwrap();
        state.branches.insert(folder, "other".into());
        assert_eq!(mark(&state, "b"), None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_was_heard_meanwhile_stays() {
        let (mut state, data) = with_pulls();
        let (_, asked) = state.next_pulls().unwrap();
        let entry = state.workspace.session_mut("b").unwrap();
        entry.pulls.see(&pull(2), &seen(PullState::Merged));
        hear(&mut state, &asked, PullState::Open);
        let state_of = |state: &State, session| mark(state, session).unwrap().state;
        assert_eq!(state_of(&state, "b"), contract::PullState::Merged);
        assert_eq!(state_of(&state, "c"), contract::PullState::Open);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn more_than_one_question_holds_take_turns() {
        let (mut state, data) = with_pulls();
        let folder = state.folder("a").unwrap();
        let entry = state.workspace.session("b").unwrap().clone();
        for number in 10..40 {
            let mut entry = entry.clone();
            entry.id = number.to_string();
            entry.pulls.remember(pull(number));
            state.workspace.sessions.push(entry);
        }
        assert!(state.branches.contains_key(&folder));
        let (_, first) = state.next_pulls().unwrap();
        assert_eq!(first.len(), MOST);
        hear(&mut state, &first, PullState::Open);
        assert!(state.next_pulls().is_none(), "not at once");
        state.marks.rounds.hurry("github.com");
        let (_, second) = state.next_pulls().unwrap();
        let of = |asked: &[Asked]| -> BTreeSet<u32> {
            asked.iter().map(|(pull, _)| pull.number).collect()
        };
        let all: BTreeSet<u32> = [2, 3].into_iter().chain(10..40).collect();
        assert_eq!(&of(&first) | &of(&second), all);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn near_the_limit_watches_rest_too() {
        let (mut state, data) = with_pulls();
        let (host, asked) = state.next_pulls().unwrap();
        state.pulls_read(&host, &asked, Ok(Vec::new()), Heard::Limit);
        assert_eq!(state.watching.rounds.next(&["b"], now()), None);
        state.marks.rounds.hurry(&host);
        assert!(state.next_pulls().is_none());
        std::fs::remove_dir_all(data).unwrap();
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Starting over from a message: where it takes the conversation and the files, whether the files
//! may go, and what is kept to undo it.

use std::path::Path;

use redshift_os::files::real;
use serde::{Deserialize, Serialize};

use crate::lost::Lost;
use crate::timeline::Item;
use crate::workspace::{Place, Session, Workspace};

/// A place in a conversation, in the agent's own terms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub conversation: String,
    /// The last message before it.
    pub at: String,
}

/// What a message came after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// It was the first one.
    Start,
    After(Cut),
}

/// What Git knew of the session's folder at one time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moment {
    pub head: String,
    pub branch: Option<String>,
    /// The tree of the index.
    pub index: String,
    /// The tree of the files.
    pub tree: String,
    /// A tree with what said which files Git ignores.
    pub rules: String,
}

/// Where a message of the user can be taken back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub origin: Origin,
    /// Only of a session in a worktree of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moment: Option<Moment>,
}

/// Which conversation of the agent's a session has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    pub conversation: Option<String>,
    pub started: bool,
    pub cut: Option<Cut>,
    pub last: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<Lost>,
}

impl Session {
    /// What the next message comes after. `None` if that is not known for certain, as after a turn
    /// that a crash cut off.
    pub fn origin(&self) -> Option<Origin> {
        if self.lost.is_some() {
            return None;
        }
        if self.started {
            let at = self.last.clone()?;
            Some(Origin::After(Cut {
                conversation: self.conversation.clone()?,
                at,
            }))
        } else {
            Some(self.cut.clone().map_or(Origin::Start, Origin::After))
        }
    }

    pub fn talk(&self) -> Talk {
        Talk {
            conversation: self.conversation.clone(),
            started: self.started,
            cut: self.cut.clone(),
            last: self.last.clone(),
            lost: self.lost,
        }
    }

    pub fn set_talk(&mut self, talk: Talk) {
        self.conversation = talk.conversation;
        self.started = talk.started;
        self.cut = talk.cut;
        self.last = talk.last;
        self.lost = talk.lost;
        self.ended = None;
    }

    /// The agent has the conversation from now on. `chosen` is its ID if the agent chose it. Without
    /// any ID it cannot be resumed, so the next process begins again.
    pub fn talk_began(&mut self, chosen: Option<String>) {
        if chosen.is_some() {
            self.conversation = chosen;
        }
        self.started = self.conversation.is_some();
        if self.started {
            self.cut = None;
            self.lost = None;
        }
    }

    /// Goes on in a copy of a conversation up to `at`, which the agent has made already.
    pub fn talk_copied(&mut self, conversation: String, at: String) {
        self.set_talk(Talk {
            conversation: Some(conversation),
            started: true,
            cut: None,
            last: Some(at),
            lost: None,
        });
    }

    /// Goes on in a new conversation that has only what came before `origin`.
    pub fn talk_from(&mut self, origin: Origin) {
        self.set_talk(Talk {
            conversation: self.agent.new_conversation(),
            started: false,
            cut: match origin {
                Origin::Start => None,
                Origin::After(cut) => Some(cut),
            },
            last: None,
            lost: None,
        });
    }
}

/// The commits that the earlier moment does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub commits: usize,
    /// Others may have them. `None` if that could not be told.
    pub pushed: Option<bool>,
}

/// What decides whether a session's files may be taken back.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a condition of its own"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// The folder now; `None` if that cannot be recorded.
    pub now: Option<Moment>,
    /// Another session works in the folder.
    pub shared: bool,
    /// An agent of an earlier launch may still work there.
    pub leftover: bool,
    /// The app pushes, or is about to.
    pub pushing: bool,
    /// A merge, a rebase or the like waits to be finished.
    pub ongoing: bool,
    pub sparse: bool,
    /// A submodule that differs.
    pub submodule: Option<String>,
    /// An ignored file that would be written over.
    pub in_the_way: Option<String>,
    pub moved: Option<Moved>,
}

/// Why the files are not taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    Shared,
    Leftover,
    Pushing,
    Ongoing,
    Unrecorded,
    OtherBranch { wanted: Option<String> },
    Sparse,
    Submodule(String),
    InTheWay(String),
}

/// What becomes of the commits since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commits {
    /// There are none.
    Same,
    /// The branch goes back too.
    Back(usize),
    /// The branch stays, and the difference becomes changes that are not committed. Going back
    /// would take a forced push.
    Stay { commits: usize, known: bool },
}

/// Whether the files may be taken back to `wanted`, and what then becomes of the commits.
pub fn judge(facts: &Facts, wanted: &Moment) -> Result<Commits, Obstacle> {
    if facts.shared {
        return Err(Obstacle::Shared);
    }
    if facts.leftover {
        return Err(Obstacle::Leftover);
    }
    if facts.pushing {
        return Err(Obstacle::Pushing);
    }
    if facts.ongoing {
        return Err(Obstacle::Ongoing);
    }
    let now = facts.now.as_ref().ok_or(Obstacle::Unrecorded)?;
    if now.branch != wanted.branch {
        return Err(Obstacle::OtherBranch {
            wanted: wanted.branch.clone(),
        });
    }
    if facts.sparse {
        return Err(Obstacle::Sparse);
    }
    if let Some(path) = &facts.submodule {
        return Err(Obstacle::Submodule(path.clone()));
    }
    if let Some(path) = &facts.in_the_way {
        return Err(Obstacle::InTheWay(path.clone()));
    }
    Ok(match facts.moved {
        None => Commits::Same,
        Some(Moved { commits, pushed }) => match pushed {
            Some(false) => Commits::Back(commits),
            Some(true) | None => Commits::Stay {
                commits,
                known: pushed.is_some(),
            },
        },
    })
}

/// Whether one of the folders is in the other, so that work in one can change the other. It goes by
/// where they really are, so it asks the system: what else decides comes first.
pub fn overlap(one: &Path, other: &Path) -> bool {
    let (one, other) = (real(one), real(other));
    one.starts_with(&other) || other.starts_with(&one)
}

/// How far starting over, or undoing it, has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Files may be touched. Found so at a launch, the app ended on the way.
    Begun,
    Done,
}

/// Why nothing may work in a session's folder until the user has decided what becomes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halfway {
    /// The app ended while the session was started over, or files could not be put back.
    Begun,
    /// What there is about it cannot be read, so it may be so.
    Unreadable,
}

impl Halfway {
    /// What a launch makes of what was saved for a session.
    pub fn found<E>(saved: &Result<Option<Rewind>, E>) -> Option<Self> {
        match saved {
            Ok(Some(rewind)) if rewind.stage == Stage::Begun => Some(Self::Begun),
            Ok(_) => None,
            Err(_) => Some(Self::Unreadable),
        }
    }
}

impl Session {
    /// Lets nothing begin by itself, and has the user see it wherever it was put away.
    pub fn stop_halfway(&mut self, halfway: Halfway) {
        self.halfway = Some(halfway);
        self.queue.hold();
        self.bring_back();
        if let Some(watch) = &mut self.watch {
            watch.rewind();
        }
    }
}

impl Workspace {
    /// Whether the session, or another one that works in its folder, was left halfway.
    pub fn is_halfway_at(&self, session: &str) -> bool {
        let Some(session) = self.session(session) else {
            return false;
        };
        let ground = self.ground_of(session);
        self.sessions
            .iter()
            .filter(|other| other.halfway.is_some())
            .any(|other| {
                let there = ground.zip(self.ground_of(other));
                other.id == session.id || there.is_some_and(|(one, other)| overlap(one, other))
            })
    }

    /// All of the folder that the session may change, if there is one already.
    pub fn ground_of<'a>(&'a self, session: &'a Session) -> Option<&'a Path> {
        match &session.place {
            Place::NewWorktree | Place::Cleared(_) => None,
            Place::Worktree(worktree) => Some(&worktree.root),
            Place::Folder => self.folder_of(session),
        }
    }
}

/// What a session was before it started over, to undo that. Saved before anything is touched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rewind {
    pub stage: Stage,
    /// The position from which on the conversation was cut.
    pub at: usize,
    /// What was there.
    pub items: Vec<Item>,
    pub talk: Talk,
    /// `None` if the session has no worktree, or it could not be recorded.
    pub moment: Option<Moment>,
    /// The files were taken back too.
    pub files: bool,
    /// Where Git keeps `moment`, for the user to find it.
    pub kept: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentId;
    use crate::queue::Queued;
    use crate::workspace::{Activity, Status, Worktree};

    fn moment(head: &str) -> Moment {
        Moment {
            head: head.into(),
            branch: Some("work".into()),
            index: "i".into(),
            tree: "t".into(),
            rules: "r".into(),
        }
    }

    fn facts() -> Facts {
        Facts {
            now: Some(moment("2")),
            ..Facts::default()
        }
    }

    #[test]
    fn commits_go_back_only_if_nobody_has_them() {
        let judged = |moved| {
            let facts = Facts { moved, ..facts() };
            judge(&facts, &moment("1")).unwrap()
        };
        let moved = |pushed| Some(Moved { commits: 2, pushed });
        assert_eq!(judged(None), Commits::Same);
        assert_eq!(judged(moved(Some(false))), Commits::Back(2));
        let stay = |known| Commits::Stay { commits: 2, known };
        assert_eq!(judged(moved(Some(true))), stay(true));
        assert_eq!(judged(moved(None)), stay(false), "it could be pushed");
    }

    #[test]
    fn files_stay_when_others_are_concerned_or_git_is_busy() {
        let stops = |change: fn(&mut Facts), obstacle| {
            let mut facts = facts();
            change(&mut facts);
            assert_eq!(judge(&facts, &moment("1")), Err(obstacle));
        };
        stops(|facts| facts.shared = true, Obstacle::Shared);
        stops(|facts| facts.leftover = true, Obstacle::Leftover);
        stops(|facts| facts.pushing = true, Obstacle::Pushing);
        stops(|facts| facts.ongoing = true, Obstacle::Ongoing);
        stops(|facts| facts.now = None, Obstacle::Unrecorded);
        stops(|facts| facts.sparse = true, Obstacle::Sparse);
        stops(
            |facts| facts.submodule = Some("lib".into()),
            Obstacle::Submodule("lib".into()),
        );
        stops(
            |facts| facts.in_the_way = Some("log".into()),
            Obstacle::InTheWay("log".into()),
        );
        let other = |facts: &mut Facts| {
            facts.now = Some(Moment {
                branch: None,
                ..moment("1")
            });
        };
        let wanted = Some("work".to_owned());
        stops(other, Obstacle::OtherBranch { wanted });
    }

    #[test]
    fn a_folder_in_another_overlaps() {
        let overlap = |one: &str, other: &str| overlap(Path::new(one), Path::new(other));
        assert!(overlap("/a/b", "/a/b"));
        assert!(overlap("/a/b", "/a/b/c"));
        assert!(overlap("/a/b/c", "/a/b"));
        assert!(!overlap("/a/b", "/a/bc"));

        let root = std::env::temp_dir().join(format!("redshift-overlap-{}", crate::id::new_id()));
        std::fs::create_dir_all(root.join("shop")).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(root.join("shop"), &link).unwrap();
        let overlap = |one: &str, other: &str| super::overlap(&root.join(one), &root.join(other));
        assert!(overlap("shop", "link"));
        assert!(
            overlap("shop/gone", "link"),
            "also what is not there any more"
        );
        assert!(!overlap("shop/gone", "link/other"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_message_comes_after_what_is_known_for_certain() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/tmp/shop"));
        let id = workspace.begin(&project, None, Place::Folder, 1);
        let session = workspace.session_mut(&id.unwrap()).unwrap();
        assert_eq!(session.origin(), Some(Origin::Start));
        session.started = true;
        assert_eq!(session.origin(), None, "nothing tells where the turn ended");
        session.last = Some("m1".into());
        let origin = session.origin().unwrap();
        let old = session.talk();
        let cut = Cut {
            conversation: old.conversation.clone().unwrap(),
            at: "m1".into(),
        };
        assert_eq!(origin, Origin::After(cut));

        session.talk_from(origin.clone());
        assert_ne!(session.conversation, old.conversation);
        assert!(!session.started);
        assert_eq!(session.origin(), Some(origin), "until the agent has it");
        session.set_talk(old.clone());
        assert_eq!(session.talk(), old);
        session.talk_from(Origin::Start);
        assert_eq!(session.origin(), Some(Origin::Start));
    }

    #[test]
    fn an_agent_can_choose_the_id_of_a_conversation() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/tmp/shop"));
        let id = workspace.begin(&project, None, Place::Folder, 1);
        let session = workspace.session_mut(&id.unwrap()).unwrap();
        let own = session.conversation.clone();
        assert!(own.is_some(), "Claude Code gets it from here");
        session.talk_began(None);
        assert_eq!((&session.conversation, session.started), (&own, true));

        let cut = Cut {
            conversation: "old".into(),
            at: "m1".into(),
        };
        session.agent = AgentId::Unknown("other".into());
        session.talk_from(Origin::After(cut.clone()));
        assert_eq!(session.conversation, None);
        session.talk_began(None);
        assert!(!session.started, "it ended before it told the ID");
        assert_eq!(session.origin(), Some(Origin::After(cut)));
        session.talk_began(Some("new".into()));
        assert_eq!(session.conversation.as_deref(), Some("new"));
        assert!(session.started && session.cut.is_none());
        assert_eq!(session.origin(), None, "until a turn ends");
    }

    #[test]
    fn nothing_begins_by_itself_in_a_folder_left_halfway() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/tmp/shop"));
        let tree = |root: &str| {
            Place::Worktree(Worktree {
                root: root.into(),
                folder: Path::new(root).join("app"),
                branch: "work".into(),
                base: "1".into(),
                base_branch: None,
            })
        };
        let places = [
            tree("/trees/a"),
            tree("/trees/a"),
            tree("/trees/b"),
            Place::Folder,
            Place::NewWorktree,
        ];
        let ids = places.map(|place| {
            let id = workspace.begin(&project, None, Place::Folder, 1);
            let session = workspace.session_mut(&id.unwrap()).unwrap();
            session.title = "Work".into();
            session.place = place;
            session.id.clone()
        });
        assert_eq!(workspace.attention(|_| Activity::Idle).len(), 0);
        let session = workspace.session_mut(&ids[0]).unwrap();
        session.queue.push(Queued {
            id: "q".into(),
            text: "next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        session.archive(0);
        session.stop_halfway(Halfway::Begun);
        assert!(!session.archived && session.queue.is_on_hold());
        assert!(!session.can_be_archived(Activity::Idle));
        assert!(!session.can_be_snoozed(Activity::Idle));
        session.settle();
        assert_eq!(session.status(Activity::Idle), Status::Halfway);
        let found = workspace.attention(|_| Activity::Idle);
        assert_eq!(found.len(), 1, "also when it is not open");
        assert_eq!(found[0].id, ids[0]);
        let stopped = ids.each_ref().map(|id| workspace.is_halfway_at(id));
        assert_eq!(stopped, [true, true, false, false, false]);
    }
}

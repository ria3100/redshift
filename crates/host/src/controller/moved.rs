// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A project whose folder was moved: the user chooses it again, and the sessions go on there. Only
//! the same repository will do, so what tells it from others is noted while the folder is there.

use std::path::{Path, PathBuf};

use redshift_core::text::visible;
use redshift_core::workspace::{Activity, Origin, Place};
use redshift_os::sha256;

use super::question::About;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::memory::Memory;
use crate::profile;
use crate::snapshot::{activity_of, with_tilde};
use crate::work::{self, repository};
use redshift_protocol::message::{Answer, Question};

/// What a folder is to a project.
enum Match {
    Same,
    Other,
    /// Nothing is known to compare it with.
    Unsure,
}

/// A session's name and the root of its worktree.
type Tree = (String, PathBuf);

/// What does not belong to the new folder yet.
struct Left {
    /// The sessions whose worktrees could not be connected.
    sessions: Vec<String>,
    /// Where the project's bots still have what they remember.
    memory: Option<PathBuf>,
}

impl Left {
    fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.memory.is_none()
    }

    fn text(&self) -> String {
        let mut parts = Vec::new();
        if !self.sessions.is_empty() {
            let names = self.sessions.join("\n");
            parts.push(tr!("dialog-moved-left-worktrees", names = names));
        }
        if let Some(memory) = &self.memory {
            parts.push(tr!("dialog-moved-left-memory", folder = shown(memory)));
        }
        parts.join("\n\n")
    }
}

/// Which repository the folder is in, if it is in one. Goes by what is `known`, as looking for the
/// first commit can take long.
fn origin_of(folder: &Path, known: Option<Origin>) -> Option<Origin> {
    let repository = repository(folder).filter(redshift_git::Repository::is_repository)?;
    let mut commits = known.map_or_default(|known| known.commits);
    if commits.is_empty() {
        commits = repository.first_commits().unwrap_or_default();
    }
    let addresses = repository.addresses().unwrap_or_default();
    let origin = Origin {
        commits,
        remotes: marks(&addresses),
    };
    (!origin.is_empty()).then_some(origin)
}

fn marks(addresses: &[String]) -> Vec<String> {
    let marks = addresses.iter().map(|address| sha256(address.as_bytes()));
    marks.collect()
}

fn compare(folder: &Path, origin: Option<&Origin>) -> Match {
    let Some(origin) = origin else {
        return Match::Unsure;
    };
    // Without Git nothing can be told.
    let Some(repository) = repository(folder) else {
        return Match::Unsure;
    };
    let remotes = marks(&repository.addresses().unwrap_or_default());
    if origin.is_in(|commit| repository.knows(commit), &remotes) {
        Match::Same
    } else {
        Match::Other
    }
}

/// Connects the worktrees that are there to the repository in `folder`. Returns the sessions of
/// those that it does not have. `from` is where the project was.
fn rejoin(folder: &Path, from: &Path, trees: Vec<Tree>) -> Vec<String> {
    let repository = repository(folder);
    let joins = |root: &Path| {
        let done = repository
            .as_ref()
            .map(|repository| repository.rejoin(root, from));
        done.is_some_and(|done| {
            done.inspect_err(|error| {
                eprintln!("redshift: left {} as it is: {error}", root.display());
            })
            .is_ok()
        })
    };
    let there = trees.into_iter().filter(|(_, root)| root.is_dir());
    let left = there.filter(|(_, root)| !joins(root));
    left.map(|(name, _)| name).collect()
}

/// Does what the user decided about a folder that is gone.
pub(super) fn follow(at: ScreenId, about: About, answer: Answer) {
    match (about, answer) {
        (About::NoFolder { project }, Answer::Confirmed) => {
            with(|state| state.choose_moved(at, project));
        }
        (About::MovedProject { project }, Answer::Paths { paths }) => {
            if let Some(folder) = paths.into_iter().next() {
                chosen(at, project, folder.into());
            }
        }
        (About::UseFolder { project, folder }, Answer::Confirmed) => begin(at, project, folder),
        _ => {}
    }
}

/// The user chose `folder` as where the project is now.
fn chosen(at: ScreenId, project: String, folder: PathBuf) {
    let origin = with(|state| {
        if state.refuses(at, &project, Some(&folder)) {
            return None;
        }
        Some(state.workspace.project(&project)?.origin.clone())
    });
    let Some(origin) = origin.flatten() else {
        return;
    };
    let compared = {
        let folder = folder.clone();
        move || compare(&folder, origin.as_ref())
    };
    work::away(compared, move |found| match found {
        Match::Same => begin(at, project, folder),
        Match::Other => {
            with(|state| {
                state.tell_user(Some(at), || {
                    (
                        tr!("dialog-moved-refused"),
                        tr!("dialog-moved-other", folder = shown(&folder)),
                    )
                });
            });
        }
        Match::Unsure => {
            with(|state| state.ask_user(at, About::UseFolder { project, folder }));
        }
    });
}

/// Goes to `folder`, unless something is in the way by now.
fn begin(at: ScreenId, project: String, folder: PathBuf) {
    let found = with(|state| {
        if state.refuses(at, &project, Some(&folder)) {
            return None;
        }
        let entry = state.workspace.project(&project)?;
        Some((entry.path.clone(), state.trees_of(&project)))
    });
    let Some((from, trees)) = found.flatten() else {
        return;
    };
    let moves = {
        let folder = folder.clone();
        move || {
            let left = Left {
                sessions: rejoin(&folder, &from, trees),
                memory: Memory::move_project(&profile::bots(), &from, &folder).err(),
            };
            // Not what was known: the user may have agreed to another repository.
            (left, origin_of(&folder, None))
        }
    };
    work::away(moves, move |(left, origin)| {
        with(|state| state.moved(at, &project, &folder, &left, origin));
        refresh_soon();
    });
}

fn shown(folder: &Path) -> String {
    visible(&with_tilde(folder)).into_owned()
}

impl State {
    /// Notes which repository each project is in whose folder is there.
    pub(super) fn note_origins(&self) {
        let projects = self.workspace.projects.iter();
        let projects: Vec<_> = projects
            .map(|project| {
                (
                    project.id.clone(),
                    project.path.clone(),
                    project.origin.clone(),
                )
            })
            .collect();
        let look = move || {
            let found = projects.into_iter().filter_map(|(project, folder, known)| {
                let origin = origin_of(&folder, known.clone())?;
                (known.as_ref() != Some(&origin)).then_some((project, folder, origin))
            });
            found.collect::<Vec<_>>()
        };
        work::away(look, |found| {
            with(|state| {
                let is_new = !found.is_empty();
                for (project, folder, origin) in found {
                    let entry = state.workspace.project_mut(&project);
                    if let Some(entry) = entry.filter(|entry| entry.path == folder) {
                        entry.origin = Some(origin);
                    }
                }
                if is_new {
                    state.save_workspace();
                }
            });
        });
    }

    /// Has the user choose where the project's folder is now.
    pub(super) fn choose_moved(&mut self, at: ScreenId, project: String) {
        if !self.refuses(at, &project, None) {
            self.ask_user(at, About::MovedProject { project });
        }
    }

    /// Why the project cannot go to another folder now, or not to `folder`.
    fn refusal(&self, project: &str, folder: Option<&Path>) -> Option<String> {
        let entry = self.workspace.project(project)?;
        // Its worktrees belong to that one.
        if entry.path.is_dir() {
            return Some(tr!("dialog-moved-is-there", folder = shown(&entry.path)));
        }
        if self.workspace.sessions_of(project).any(|session| {
            activity_of(&self.lives, &session.id) != Activity::Idle
                || !self.active_runs(&session.id).is_empty()
                || !self.can_delete(&session.id)
        }) {
            return Some(tr!("dialog-moved-busy"));
        }
        let folder = folder?;
        if let Some(other) = (self.workspace.projects.iter()).find(|other| other.path == folder) {
            let name = visible(&other.name).into_owned();
            let folder = shown(folder);
            return Some(tr!("dialog-moved-taken", folder = folder, name = name));
        }
        let mut places = self.workspace.sessions.iter().map(|session| &session.place);
        let is_worktree = places.any(
            |place| matches!(place, Place::Worktree(worktree) if folder.starts_with(&worktree.root)),
        );
        is_worktree.then(|| tr!("dialog-moved-worktree", folder = shown(folder)))
    }

    /// Tells the user why not, if there is a reason. Returns whether there is.
    fn refuses(&mut self, at: ScreenId, project: &str, folder: Option<&Path>) -> bool {
        let why = self.made_for(at, |_| {
            let why = self.refusal(project, folder)?;
            Some((tr!("dialog-moved-refused"), why))
        });
        let Some(words) = why.flatten() else {
            return false;
        };
        self.tell_user(Some(at), || words.clone());
        true
    }

    /// About a project's folder that is gone. `None` if it is there.
    pub(super) fn question_of_moving(&self, about: &About) -> Option<Question> {
        let (About::NoFolder { project }
        | About::MovedProject { project }
        | About::UseFolder { project, .. }) = about
        else {
            return None;
        };
        let entry = self.workspace.project(project)?;
        if entry.path.is_dir() {
            return None;
        }
        let name = visible(&entry.name).into_owned();
        Some(match about {
            About::MovedProject { .. } => Question::Folder {
                message: tr!("dialog-moved-message", name = name),
                button: tr!("dialog-moved-button"),
            },
            About::UseFolder { folder, .. } => Question::Confirm {
                title: tr!("dialog-moved-unsure-title", name = name),
                message: tr!("dialog-moved-unsure-message", folder = shown(folder)),
                button: tr!("dialog-moved-button"),
            },
            _ => Question::Confirm {
                title: tr!("dialog-no-folder-title"),
                message: tr!("dialog-no-folder-message", path = shown(&entry.path)),
                button: tr!("dialog-moved-choose"),
            },
        })
    }

    fn trees_of(&self, project: &str) -> Vec<Tree> {
        let sessions = self.workspace.sessions_of(project);
        sessions
            .filter_map(|session| match &session.place {
                Place::Worktree(worktree) => {
                    Some((visible(session.name()).into_owned(), worktree.root.clone()))
                }
                _ => None,
            })
            .collect()
    }

    fn moved(
        &mut self,
        at: ScreenId,
        project: &str,
        folder: &Path,
        left: &Left,
        origin: Option<Origin>,
    ) {
        self.workspace.move_project(project, folder);
        if let Some(entry) = self.workspace.project_mut(project) {
            entry.origin = origin;
        }
        let sessions: Vec<String> = (self.workspace.sessions_of(project))
            .map(|session| session.id.clone())
            .collect();
        // They began in the old folder. The next message begins them again.
        for session in sessions {
            if let Some(live) = self.lives.get_mut(&session)
                && live.activity() == Activity::Idle
            {
                live.exchange.agent = None;
            }
        }
        self.save_workspace();
        self.read_branches();
        self.read_bots();
        self.examine_schedules();
        self.follow_selection();
        if !left.is_empty() {
            self.tell_user(Some(at), || (tr!("dialog-moved-left-title"), left.text()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use redshift_core::workspace::Worktree;

    use super::super::testing::{take, with_sessions};
    use super::super::{STATE, now, perform, question::answered};
    use super::*;
    use crate::agent::testing::caller;
    use crate::process::testing::idle;
    use redshift_protocol::contract::Action;
    use redshift_protocol::message::ToScreen;

    const AT: ScreenId = ScreenId::WINDOW;

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn git(folder: &Path, args: &[&str]) {
        let mut git = Command::new("git");
        git.current_dir(folder).args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ]);
        assert!(git.args(args).status().unwrap().success(), "{args:?}");
    }

    fn make_repository(folder: &Path, message: &str) {
        std::fs::create_dir_all(folder).unwrap();
        git(folder, &["init", "-q", "-b", "main"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    /// A project in the folder "shop", with the sessions "a", "b" and "c".
    struct App {
        data: PathBuf,
        project: String,
    }

    impl App {
        fn new() -> Self {
            let (state, data) = with_sessions();
            let data = data.canonicalize().unwrap();
            let project = state.workspace.projects[0].id.clone();
            STATE.set(Some(state));
            let app = Self { data, project };
            on(|state| {
                state.workspace.project_mut(&app.project).unwrap().path = app.at("shop");
            });
            app
        }

        /// The project is in a repository, which is noted.
        fn in_repository() -> Self {
            let app = Self::new();
            make_repository(&app.at("shop"), "first");
            on(|state| state.note_origins());
            while work::go_on() {}
            assert!(on(|state| state.workspace.projects[0].origin.is_some()));
            app
        }

        fn at(&self, name: &str) -> PathBuf {
            self.data.join(name)
        }

        fn rename(&self, from: &str, to: &str) {
            std::fs::rename(self.at(from), self.at(to)).unwrap();
        }

        /// What the user is asked or told when they want to choose the folder again.
        fn choose(&self) -> (String, Question) {
            let project = self.project.clone();
            perform(AT, Action::ChooseProjectFolder { project });
            asked().unwrap()
        }

        /// Chooses the folder, and returns what the user is asked or told then.
        fn go_to(&self, name: &str) -> Option<(String, Question)> {
            let (id, question) = self.choose();
            assert!(matches!(question, Question::Folder { .. }), "{question:?}");
            let folder = self.at(name).to_string_lossy().into_owned();
            answered(
                AT,
                &id,
                Answer::Paths {
                    paths: vec![folder],
                },
            );
            while work::go_on() {}
            asked()
        }

        fn folder(&self) -> PathBuf {
            on(|state| state.workspace.project(&self.project).unwrap().path.clone())
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn asked() -> Option<(String, Question)> {
        crate::controller::shown(AT, u64::MAX);
        let sent = on(|state| take(state, AT));
        let mut asked = sent.into_iter().filter_map(|what| match what {
            ToScreen::Ask { id, question } => Some((id, question)),
            _ => None,
        });
        let first = asked.next();
        assert!(asked.next().is_none(), "one dialog at a time");
        first
    }

    fn told((id, question): (String, Question)) -> String {
        let Question::Notice { message, .. } = question else {
            panic!("{question:?}");
        };
        answered(AT, &id, Answer::Cancelled);
        message
    }

    #[test]
    fn a_project_goes_on_where_its_repository_is_now() {
        let app = App::in_repository();
        let root = give_worktree(&app, "shop");
        on(|state| {
            let (agent, _) = caller(idle());
            state.lives.get_mut("a").unwrap().exchange.agent = Some(agent);
        });
        app.rename("shop", "store");
        assert!(work::repository(&root).unwrap().head().is_err());
        assert_eq!(app.go_to("store"), None);
        assert_eq!(app.folder(), app.at("store"));
        assert!(work::repository(&root).unwrap().head().is_ok());
        on(|state| {
            assert!(
                state.lives["a"].exchange.agent.is_none(),
                "it was in the old one"
            );
            assert_eq!(state.workspace.sessions.len(), 3);
            assert_eq!(state.workspace.projects[0].name, "store");
            assert!(!state.missing.contains(&app.project));
        });
    }

    #[test]
    fn a_worktree_that_the_repository_does_not_have_is_named() {
        let app = App::in_repository();
        make_repository(&app.at("elsewhere"), "other");
        give_worktree(&app, "elsewhere");
        app.rename("shop", "store");
        let left = tr!("dialog-moved-left-worktrees", names = "b");
        assert_eq!(told(app.go_to("store").unwrap()), left);
        assert_eq!(app.folder(), app.at("store"), "the project goes on");
    }

    fn give_worktree(app: &App, repository: &str) -> PathBuf {
        let root = app.at("tree");
        let path = root.to_str().unwrap();
        let add = ["worktree", "add", "-q", "-b", "b", path];
        git(&app.at(repository), &add);
        on(|state| {
            state.workspace.session_mut("b").unwrap().place = Place::Worktree(Worktree {
                root: root.clone(),
                folder: root.clone(),
                branch: "b".into(),
                base: "main".into(),
                base_branch: None,
            });
        });
        root
    }

    #[test]
    fn what_was_cut_off_before_it_was_saved_can_be_done_again() {
        let app = App::in_repository();
        let root = give_worktree(&app, "shop");
        app.rename("shop", "store");
        let saved = on(|state| state.workspace.clone());
        assert_eq!(app.go_to("store"), None);
        // As after a launch.
        on(|state| state.workspace = saved);
        assert_eq!(app.folder(), app.at("shop"));
        assert_eq!(app.go_to("store"), None);
        assert_eq!(app.folder(), app.at("store"));
        assert!(work::repository(&root).unwrap().head().is_ok());
    }

    #[test]
    fn a_copy_leaves_the_worktrees_as_they_are() {
        let app = App::in_repository();
        let root = give_worktree(&app, "shop");
        git(&app.at("shop"), &["clone", "-q", ".", "../copy"]);
        app.rename("shop", "store");
        let link = || std::fs::read(root.join(".git")).unwrap();
        let before = link();
        let left = tr!("dialog-moved-left-worktrees", names = "b");
        assert_eq!(told(app.go_to("copy").unwrap()), left);
        assert_eq!(link(), before);
    }

    #[test]
    fn another_repository_is_refused() {
        let app = App::in_repository();
        make_repository(&app.at("other"), "other");
        std::fs::create_dir(app.at("plain")).unwrap();
        app.rename("shop", "store");
        for name in ["other", "plain"] {
            let why = tr!("dialog-moved-other", folder = shown(&app.at(name)));
            assert_eq!(told(app.go_to(name).unwrap()), why);
        }
        assert_eq!(app.folder(), app.at("shop"));
    }

    #[test]
    fn the_user_decides_if_nothing_is_known() {
        let app = App::new();
        app.rename("shop", "store");
        for (answer, folder) in [(Answer::Cancelled, "shop"), (Answer::Confirmed, "store")] {
            let (id, question) = app.go_to("store").unwrap();
            assert!(matches!(question, Question::Confirm { .. }));
            answered(AT, &id, answer);
            while work::go_on() {}
            assert_eq!(app.folder(), app.at(folder));
        }
    }

    #[test]
    fn a_project_stays_while_its_folder_is_there_or_something_runs() {
        let app = App::in_repository();
        let there = tr!("dialog-moved-is-there", folder = shown(&app.at("shop")));
        assert_eq!(told(app.choose()), there);
        app.rename("shop", "store");
        on(|state| state.lives.get_mut("c").unwrap().working_since = Some(now()));
        assert_eq!(told(app.choose()), tr!("dialog-moved-busy"));
        on(|state| state.lives.get_mut("c").unwrap().working_since = None);
        let (id, _) = app.choose();
        on(|state| state.lives.get_mut("c").unwrap().working_since = Some(now()));
        let folder = app.at("store").to_string_lossy().into_owned();
        answered(
            AT,
            &id,
            Answer::Paths {
                paths: vec![folder],
            },
        );
        assert_eq!(told(asked().unwrap()), tr!("dialog-moved-busy"));
        assert_eq!(app.folder(), app.at("shop"));
    }

    #[test]
    fn a_folder_that_is_something_else_already_is_refused() {
        let app = App::in_repository();
        app.rename("shop", "store");
        on(|state| state.workspace.add_project(&app.at("store")));
        let taken = tr!(
            "dialog-moved-taken",
            folder = shown(&app.at("store")),
            name = "store"
        );
        assert_eq!(told(app.go_to("store").unwrap()), taken);
    }

    #[test]
    fn who_wants_to_see_a_folder_that_is_gone_can_choose_it_again() {
        let app = App::new();
        app.rename("shop", "store");
        let project = app.project.clone();
        for action in [
            Action::RevealProject { project },
            Action::RevealSession {
                session: "a".into(),
            },
        ] {
            perform(AT, action);
            assert!(on(|state| state.missing.contains(&app.project)));
            let (id, question) = asked().unwrap();
            assert!(matches!(question, Question::Confirm { .. }));
            answered(AT, &id, Answer::Confirmed);
            let (id, question) = asked().unwrap();
            assert!(matches!(question, Question::Folder { .. }));
            answered(AT, &id, Answer::Cancelled);
        }
    }
}

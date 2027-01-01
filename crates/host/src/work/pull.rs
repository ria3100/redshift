// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A new worktree with the branch of a pull request, which `gh` checks out: it knows where that is
//! from. A branch of that name that is here is never overwritten. One of a fork gets a name of its
//! own here, and nothing that is in it runs while it is checked out.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use redshift_core::pull::PullRef;
use redshift_core::start::{Fork, PullStart};
use redshift_core::text::visible;
use redshift_core::workspace::Worktree;
use redshift_git::{Detached, RemoteBranch, Repository, Source};

use super::{ADDING, Preparation, Prepared, Running, begin_in, folder_name, latest, wait};
use crate::github::owner;
use crate::login_path::login_path;
use crate::process::find_program;
use crate::snapshot::with_tilde;

const LIMIT: Duration = Duration::from_mins(5);
/// Bytes kept of what `gh` says about a failure.
const MOST_ERROR: u64 = 64 * 1024;

pub(super) fn begin(
    preparation: &Preparation,
    repository: &Repository,
    pull: &PullStart,
    running: &Mutex<Running>,
) -> Prepared {
    let title = Some(visible(&pull.title).into_owned());
    let made = find_program("gh", &[])
        .ok_or_else(|| not_fetched(pull))
        .and_then(|gh| {
            let parent = crate::profile::worktrees().join(folder_name(&preparation.project_name));
            make(
                &gh,
                repository,
                &parent,
                &preparation.reserved,
                pull,
                running,
            )
        });
    match made {
        Ok(worktree) => Prepared {
            title,
            pull: Some(PullRef {
                host: pull.host.clone(),
                repository: pull.repository.clone(),
                number: pull.number,
                branch: worktree.branch.clone(),
            }),
            ..begin_in(preparation, repository, worktree, running)
        },
        Err(problem) => Prepared {
            title,
            problem: Some(problem),
            ..Prepared::default()
        },
    }
}

/// Fails with what the user is told, and with nothing left of the worktree.
fn make(
    gh: &Path,
    repository: &Repository,
    parent: &Path,
    reserved: &[std::path::PathBuf],
    pull: &PullStart,
    running: &Mutex<Running>,
) -> Result<Worktree, String> {
    // `gh` takes none that looks like an option.
    if pull.head.starts_with('-') {
        return Err(tr!("start-dash", branch = visible(&pull.head).into_owned()));
    }
    if let Some(taken) = taken(repository, pull, None) {
        return Err(taken);
    }
    let own = match &pull.fork {
        Some(fork) => Some(own_branch(repository, pull, fork)?),
        None => None,
    };
    let made = {
        let _alone = ADDING.lock().unwrap_or_else(PoisonError::into_inner);
        repository.add_detached_worktree(parent, &pull.head, reserved)
    };
    let made = made.map_err(|error| super::no_worktree(&error))?;
    let worktree = check_out(gh, repository, &made, pull, own.as_ref(), running);
    if worktree.is_err() {
        // Only Git and its hooks have been in it, and what it has checked out is on a branch.
        if let Err(error) = repository.clear_worktree(&made.root, true) {
            redshift_core::log::could_not_for("remove a worktree", format_args!("{error:?}"));
        }
        super::leave_parent(&made.root);
        if let Some(own) = own.filter(|own| !own.was_here) {
            // It is not there if nothing was fetched.
            let _ = repository.drop_branch(&own.name);
        }
    }
    worktree
}

/// The branch here of a pull request from a fork.
struct Own {
    name: String,
    was_here: bool,
    source: Source,
}

fn own_branch(repository: &Repository, pull: &PullStart, fork: &Fork) -> Result<Own, String> {
    let is_same = |source: &Source| {
        owner(&source.address).is_some_and(|owner| pull.is_from(owner, &source.reference))
    };
    let (name, was_here) = repository
        .branch_for(pull.branches(), is_same)
        .ok()
        .flatten()
        .ok_or_else(|| not_fetched(pull))?;
    let of = |wanted: &str| {
        repository
            .address_of(wanted, &pull.repository)
            .unwrap_or_else(|| format!("https://{}/{wanted}.git", pull.host))
    };
    let source = match &fork.repository {
        Some(there) if fork.can_push => Source {
            address: of(there),
            reference: format!("refs/heads/{}", pull.head),
        },
        // GitHub takes no push to that, so none can go to the user's own repository instead.
        _ => Source {
            address: (repository.remote_of(&pull.repository))
                .unwrap_or_else(|| of(&pull.repository)),
            reference: pull.reference(),
        },
    };
    Ok(Own {
        name,
        was_here,
        source,
    })
}

fn check_out(
    gh: &Path,
    repository: &Repository,
    made: &Detached,
    pull: &PullStart,
    own: Option<&Own>,
    running: &Mutex<Running>,
) -> Result<Worktree, String> {
    let mut command = Command::new(gh);
    command.args(["pr", "checkout", &pull.url()]);
    if let Some(own) = own {
        command.args(["--branch", &own.name]);
        let settings = repository.inert();
        command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        for (at, (key, value)) in settings.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{at}"), key);
            command.env(format!("GIT_CONFIG_VALUE_{at}"), value);
        }
    }
    command
        .current_dir(&made.root)
        .env("PATH", login_path())
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        // What Git says is looked at.
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut said = None;
    let done = wait(&mut command, running, Some(LIMIT), |child| {
        let pipe = child.stderr.take();
        said = Some(std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = (&mut pipe).take(MOST_ERROR).read_to_end(&mut bytes);
                let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }));
    });
    let there = repository.at(&made.root);
    if !done.unwrap_or_default() {
        let said = said.and_then(|said| said.join().ok()).unwrap_or_default();
        return Err(why_not(repository, made, pull, &said));
    }
    let (Some(branch), Ok(base)) = (there.branch(), there.head()) else {
        return Err(not_fetched(pull));
    };
    if let Some(own) = own
        && (branch != own.name || repository.set_source(&branch, &own.source).is_err())
    {
        return Err(not_fetched(pull));
    }
    if !made.folder.is_dir() {
        let branch = visible(&branch).into_owned();
        return Err(tr!("place-branch-no-folder", branch = branch));
    }
    // For the changes of the whole branch. Without it they are compared with what is known here.
    if let Some(remote) = repository.base_remote() {
        let name = pull.base.clone();
        latest::freshen(repository, &RemoteBranch { remote, name }, running);
    }
    Ok(Worktree {
        root: made.root.clone(),
        folder: made.folder.clone(),
        branch,
        base,
        base_branch: Some(pull.base.clone()),
    })
}

fn why_not(repository: &Repository, made: &Detached, pull: &PullStart, said: &str) -> String {
    if let Some(taken) = taken(repository, pull, Some(made)) {
        return taken;
    }
    if said.contains("fast-forward") {
        return tr!("start-differs", branch = visible(&pull.head).into_owned());
    }
    not_fetched(pull)
}

/// That another worktree than `made` has its branch.
fn taken(repository: &Repository, pull: &PullStart, made: Option<&Detached>) -> Option<String> {
    let open = repository.open_branches().ok()?;
    let open = open.iter().find(|open| {
        let source = (open.source.as_ref())
            .and_then(|source| Some((owner(&source.address)?, &*source.reference)));
        pull.is_on(&open.branch, source)
            && !made.is_some_and(|made| is_same(&open.root, &made.root))
    })?;
    Some(tr!(
        "start-taken",
        branch = visible(&open.branch).into_owned(),
        folder = visible(&with_tilde(&open.root)).into_owned()
    ))
}

pub(crate) fn is_same(one: &Path, other: &Path) -> bool {
    one == other || one.canonicalize().ok() == other.canonicalize().ok()
}

fn not_fetched(pull: &PullStart) -> String {
    tr!("start-not-fetched", number = pull.number.to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    use redshift_git::{Destination, Known};

    use super::super::tests::{Fixture, git};
    use super::super::{Commands, lock};
    use super::*;

    fn pull(head: &str) -> PullStart {
        PullStart {
            host: "github.com".into(),
            repository: "o/r".into(),
            number: 12,
            title: "Fix the keys".into(),
            head: head.into(),
            base: "main".into(),
            fork: None,
        }
    }

    /// Does `script` in place of `gh`.
    fn fake(fixture: &Fixture, script: &str) -> PathBuf {
        let gh = fixture.folder.join("gh");
        std::fs::write(&gh, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        gh
    }

    fn made(fixture: &Fixture, script: &str, head: &str) -> Result<Worktree, String> {
        made_for(fixture, script, &pull(head))
    }

    fn made_for(fixture: &Fixture, script: &str, pull: &PullStart) -> Result<Worktree, String> {
        let gh = fake(fixture, script);
        let parent = fixture.folder.join("pulls");
        make(
            &gh,
            &fixture.repository,
            &parent,
            &[],
            pull,
            &Mutex::default(),
        )
    }

    /// Nothing is left of the worktree, neither its folder nor what Git knows of it.
    fn is_clean(fixture: &Fixture) -> bool {
        let list = fixture.repository.worktree_on("keys").unwrap();
        !fixture.folder.join("pulls").exists() && list.is_none()
    }

    #[test]
    fn a_worktree_begins_with_what_gh_checks_out() {
        let fixture = Fixture::new();
        let script = "echo \"$@\" > ../../said; git switch -q -c keys";
        let worktree = made(&fixture, script, "keys").unwrap();
        let said = std::fs::read_to_string(fixture.folder.join("said")).unwrap();
        assert_eq!(said, "pr checkout https://github.com/o/r/pull/12\n");
        assert_eq!(worktree.root, fixture.folder.join("pulls/keys"));
        assert_eq!(worktree.branch, "keys");
        assert_eq!(worktree.base_branch.as_deref(), Some("main"));
        let head = fixture.repository.head().unwrap();
        assert_eq!(worktree.base, head);
    }

    #[test]
    fn a_branch_that_is_in_use_is_told_with_its_folder() {
        let fixture = Fixture::new();
        let problem = made(&fixture, "git switch -q fix", "fix").unwrap_err();
        let folder = fixture.repository.worktree_on("fix").unwrap().unwrap();
        let folder = with_tilde(&folder);
        assert_eq!(problem, tr!("start-taken", branch = "fix", folder = folder));
        assert!(is_clean(&fixture));
    }

    #[test]
    fn another_branch_of_that_name_stays_as_it_is() {
        let fixture = Fixture::new();
        let project = fixture.folder.join("shop");
        git(&project, &["switch", "-q", "-c", "keys"]);
        git(&project, &["commit", "-q", "--allow-empty", "-m", "mine"]);
        let mine = fixture.repository.head().unwrap();
        git(&project, &["switch", "-q", "main"]);
        git(&project, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
        let script = "git switch -q keys && git merge --ff-only main";
        let problem = made(&fixture, script, "keys").unwrap_err();
        assert_eq!(problem, tr!("start-differs", branch = "keys"));
        assert!(is_clean(&fixture));
        let kept = fixture.repository.base_here("keys").unwrap();
        assert_eq!(kept.commit, mine);
    }

    #[test]
    fn nothing_is_left_of_what_could_not_be_fetched() {
        let fixture = Fixture::new();
        for script in ["echo no network >&2; touch left; exit 1", "exit 0"] {
            let problem = made(&fixture, script, "keys").unwrap_err();
            assert_eq!(problem, tr!("start-not-fetched", number = "12"), "{script}");
            assert!(is_clean(&fixture), "{script}");
        }
    }

    #[test]
    fn a_stopped_session_runs_no_gh() {
        let fixture = Fixture::new();
        let commands = Commands(std::sync::Arc::default());
        let running = commands.0.clone();
        drop(commands);
        assert!(lock(&running).stopped);
        let gh = fake(&fixture, "touch ../../ran");
        let parent = fixture.folder.join("pulls");
        let made = make(
            &gh,
            &fixture.repository,
            &parent,
            &[],
            &pull("keys"),
            &running,
        );
        assert!(made.is_err());
        assert!(!fixture.folder.join("ran").exists());
        assert!(is_clean(&fixture));
    }

    const ORIGIN: &str = "git@github.com:o/r.git";
    const GUEST: &str = "git@github.com:guest/r.git";
    /// What `gh` does for a fork: the branch and where it is from. `$5` is its name here.
    const FETCH: &str = "git switch -q -c \"$5\" && git config \"branch.$5.remote\" origin";

    fn foreign(head: &str, can_push: bool) -> PullStart {
        PullStart {
            fork: Some(Fork {
                repository: Some("guest/r".into()),
                can_push,
            }),
            ..pull(head)
        }
    }

    fn with_remote() -> Fixture {
        let fixture = Fixture::new();
        let project = fixture.folder.join("shop");
        git(&project, &["remote", "add", "origin", ORIGIN]);
        git(&project, &["config", "remote.pushDefault", "origin"]);
        // No test reaches GitHub.
        git(&project, &["config", "protocol.allow", "never"]);
        fixture
    }

    fn destination(fixture: &Fixture, worktree: &Worktree) -> Destination {
        let there = fixture.repository.at(&worktree.folder);
        there.publication(&Known::default()).unwrap().destination
    }

    #[test]
    fn a_push_to_a_fork_goes_to_the_branch_there() {
        let fixture = with_remote();
        let worktree = made_for(&fixture, FETCH, &foreign("main", true)).unwrap();
        assert_eq!(worktree.branch, "pr-12/main");
        let wanted = Destination::To {
            remote: GUEST.into(),
            branch: "main".into(),
        };
        assert_eq!(destination(&fixture, &worktree), wanted);
    }

    #[test]
    fn a_fork_with_a_remote_of_its_own_is_pushed_to_there() {
        let fixture = with_remote();
        let project = fixture.folder.join("shop");
        git(&project, &["remote", "add", "guest", "work:guest/r.git"]);
        // `gh` follows the branch of the remote then.
        let script = "git switch -q -c \"$5\" && git config \"branch.$5.remote\" guest \
            && git config \"branch.$5.merge\" refs/heads/keys";
        let worktree = made_for(&fixture, script, &foreign("keys", true)).unwrap();
        let wanted = Destination::To {
            remote: "work:guest/r.git".into(),
            branch: "keys".into(),
        };
        assert_eq!(destination(&fixture, &worktree), wanted);
    }

    #[test]
    fn nothing_is_pushed_where_the_user_may_not() {
        let fixture = with_remote();
        let worktree = made_for(&fixture, FETCH, &foreign("keys", false)).unwrap();
        let wanted = Destination::Closed {
            remote: "origin".into(),
            pull: 12,
        };
        assert_eq!(destination(&fixture, &worktree), wanted);
    }

    #[test]
    fn another_name_is_taken_if_the_first_cannot_be() {
        let fixture = with_remote();
        let project = fixture.folder.join("shop");
        git(&project, &["branch", "pr-12"]);
        let worktree = made_for(&fixture, FETCH, &foreign("keys", true)).unwrap();
        assert_eq!(worktree.branch, "pr-12-keys");
        let long = "k".repeat(240);
        git(&project, &["branch", "-D", "pr-12"]);
        let other = PullStart {
            number: 13,
            ..foreign(&long, true)
        };
        let worktree = made_for(&fixture, FETCH, &other).unwrap();
        assert_eq!(worktree.branch, format!("pr-13/{}", "k".repeat(60)));
        let Destination::To { branch, .. } = destination(&fixture, &worktree) else {
            panic!("it can be pushed");
        };
        assert_eq!(branch, long, "the whole name there");
    }

    #[test]
    fn one_that_looks_like_an_option_is_told_of_and_reaches_no_command() {
        let fixture = with_remote();
        for pull in [foreign("-rf", true), pull("--force")] {
            let problem = made_for(&fixture, "touch ../../ran", &pull).unwrap_err();
            assert_eq!(problem, tr!("start-dash", branch = pull.head.clone()));
        }
        assert!(!fixture.folder.join("ran").exists());
        assert!(is_clean(&fixture));
    }

    #[test]
    fn the_same_one_is_not_opened_twice_and_its_branch_is_used_again() {
        let fixture = with_remote();
        let pull = foreign("keys", true);
        let first = made_for(&fixture, FETCH, &pull).unwrap();
        let problem = made_for(&fixture, "touch ../../ran", &pull).unwrap_err();
        let folder = with_tilde(&first.root.canonicalize().unwrap());
        let wanted = tr!("start-taken", branch = "pr-12/keys", folder = folder);
        assert_eq!(problem, wanted);
        assert!(!fixture.folder.join("ran").exists());
        fixture
            .repository
            .clear_worktree(&first.root, true)
            .unwrap();
        let again = made_for(&fixture, "git switch -q \"$5\"", &pull).unwrap();
        assert_eq!(again.branch, "pr-12/keys");
    }

    #[test]
    fn no_branch_is_left_of_a_fork_that_could_not_be_fetched() {
        let fixture = with_remote();
        let script = format!("{FETCH}; exit 1");
        assert!(made_for(&fixture, &script, &foreign("keys", true)).is_err());
        let left = fixture.repository.base_here("pr-12/keys");
        assert!(left.is_err());
        assert!(is_clean(&fixture));
    }

    /// With a branch `theirs` that has programs in every place that Git may run one from, as the
    /// user's settings name them.
    fn with_traps(fixture: &Fixture) {
        let project = fixture.folder.join("shop");
        git(&project, &["switch", "-q", "-c", "theirs"]);
        std::fs::create_dir(project.join("run")).unwrap();
        let ran = fixture.folder.join("ran");
        for name in [
            "post-checkout",
            "post-merge",
            "reference-transaction",
            "filter",
            "watch",
        ] {
            let program = project.join("run").join(name);
            let script = format!("#!/bin/sh\necho {name} >> '{}'\ncat\n", ran.display());
            std::fs::write(&program, script).unwrap();
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&program, mode).unwrap();
        }
        std::fs::write(project.join(".gitattributes"), "*.txt filter=own\n").unwrap();
        // Git writes it after the folder with the filter.
        std::fs::write(project.join("z.txt"), "z\n").unwrap();
        let module = "[submodule \"sub\"]\n\tpath = sub\n\turl = ../sub\n\tupdate = !run/filter\n";
        std::fs::write(project.join(".gitmodules"), module).unwrap();
        git(&project, &["add", "."]);
        let head = fixture.repository.head().unwrap();
        let link = format!("160000,{head},sub");
        git(&project, &["update-index", "--add", "--cacheinfo", &link]);
        git(&project, &["commit", "-q", "-m", "traps"]);
        git(&project, &["switch", "-q", "main"]);
        for (key, value) in [
            ("core.hooksPath", "run"),
            ("core.fsmonitor", "run/watch"),
            ("submodule.recurse", "true"),
            ("filter.own.smudge", "run/filter"),
            ("filter.own.required", "true"),
        ] {
            git(&project, &["config", key, value]);
        }
        let _ = std::fs::remove_file(ran);
    }

    #[test]
    fn nothing_of_a_fork_runs_while_it_is_checked_out() {
        let fixture = with_remote();
        with_traps(&fixture);
        // The traps work: this is what Git does by itself.
        let plain = fixture.folder.join("plain");
        let path = plain.to_str().unwrap();
        let project = fixture.folder.join("shop");
        git(&project, &["worktree", "add", "-q", "--detach", path]);
        let _ = Command::new("git")
            .args([
                "checkout",
                "-q",
                "--no-recurse-submodules",
                "--detach",
                "theirs",
            ])
            .current_dir(&plain)
            .stdin(Stdio::null())
            .status();
        let ran = fixture.folder.join("ran");
        let said = std::fs::read_to_string(&ran).unwrap();
        assert!(said.contains("post-checkout"), "{said}");
        assert!(said.contains("filter"), "{said}");
        std::fs::remove_file(&ran).unwrap();

        let script = "git checkout -q -b \"$5\" theirs && git merge -q --ff-only theirs";
        let worktree = made_for(&fixture, script, &foreign("keys", true)).unwrap();
        assert!(worktree.folder.join("z.txt").is_file());
        assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
    }
}

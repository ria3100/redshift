// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A new worktree with the branch of a pull request, which `gh` checks out: it knows where that is
//! and where a push of it goes. A branch of that name that is here is never overwritten.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use redshift_core::pull::PullRef;
use redshift_core::start::PullStart;
use redshift_core::text::visible;
use redshift_core::workspace::Worktree;
use redshift_git::{Detached, RemoteBranch, Repository};

use super::{ADDING, Preparation, Prepared, Running, begin_in, folder_name, latest, wait};
use crate::login_path::login_path;
use crate::process::find_program;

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
    let made = {
        let _alone = ADDING.lock().unwrap_or_else(PoisonError::into_inner);
        repository.add_detached_worktree(parent, &pull.head, reserved)
    };
    let made = made.map_err(|error| super::no_worktree(&error))?;
    let worktree = check_out(gh, repository, &made, pull, running);
    if worktree.is_err() {
        // Only Git and its hooks have been in it, and what it has checked out is on a branch.
        if let Err(error) = repository.clear_worktree(&made.root, true) {
            redshift_core::log::could_not_for("remove a worktree", format_args!("{error:?}"));
        }
        super::leave_parent(&made.root);
    }
    worktree
}

fn check_out(
    gh: &Path,
    repository: &Repository,
    made: &Detached,
    pull: &PullStart,
    running: &Mutex<Running>,
) -> Result<Worktree, String> {
    let mut command = Command::new(gh);
    command
        .args(["pr", "checkout", &pull.url()])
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
    // The main branch of a fork has its owner before it here.
    let with_owner = (pull.fork.as_ref()).map(|owner| format!("{owner}/{}", pull.head));
    for branch in with_owner.iter().chain([&pull.head]) {
        let used = repository.worktree_on(branch).ok().flatten();
        if let Some(root) = used.filter(|root| !is_same(root, &made.root)) {
            return tr!(
                "start-taken",
                branch = visible(branch).into_owned(),
                folder = visible(&root.display().to_string()).into_owned()
            );
        }
    }
    if said.contains("fast-forward") {
        return tr!("start-differs", branch = visible(&pull.head).into_owned());
    }
    not_fetched(pull)
}

fn is_same(one: &Path, other: &Path) -> bool {
    one == other || one.canonicalize().ok() == other.canonicalize().ok()
}

fn not_fetched(pull: &PullStart) -> String {
    tr!("start-not-fetched", number = pull.number.to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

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
        let gh = fake(fixture, script);
        let parent = fixture.folder.join("pulls");
        make(
            &gh,
            &fixture.repository,
            &parent,
            &[],
            &pull(head),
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
        let folder = folder.display().to_string();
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
}

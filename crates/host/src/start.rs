// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Looks on GitHub for the pull requests that a session can begin with. Only reads there. Whether
//! one can be merged is not asked: for many at once GitHub often fails to answer that.

use std::path::Path;

use redshift_core::start::{Home, Origin, PullStart, Wanted};
use redshift_core::watch::Ended;
use serde_json::Value;

use crate::github::{Output, Trouble, gh};

/// Shown at once.
const MOST: usize = 30;
const MOST_BYTES: u64 = 1024 * 1024;
/// GitHub takes no more in a search.
const MOST_WORDS: usize = 200;
const FIELDS: &str = "__typename number title isDraft state isCrossRepository viewerDidAuthor \
    maintainerCanModify headRefName baseRefName author{login} headRepositoryOwner{login} \
    repository{nameWithOwner}";

type Ask<'a> = &'a mut dyn FnMut(&[&str]) -> Result<Output, Trouble>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) start: PullStart,
    pub(crate) author: String,
    pub(crate) is_draft: bool,
    pub(crate) origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    Pulls {
        pulls: Vec<Found>,
        /// There are more than these.
        is_cut: bool,
    },
    Issue(u32),
    NoSuch(u32),
    Elsewhere,
}

/// `home` is the project's repository, if that was asked before.
pub(crate) fn find(
    folder: &Path,
    home: Option<Home>,
    typed: &str,
) -> Result<(Home, Heard), Trouble> {
    find_by(&mut |args| gh(folder, args, MOST_BYTES), home, typed)
}

fn find_by(ask: Ask<'_>, home: Option<Home>, typed: &str) -> Result<(Home, Heard), Trouble> {
    let home = match home {
        Some(home) => home,
        None => home_by(ask)?,
    };
    let heard = match Wanted::read(typed, &home) {
        Wanted::Any => latest(ask, &home)?,
        Wanted::Number(number) => one(ask, &home, number)?,
        Wanted::Words(words) => search(ask, &home, &words)?,
        Wanted::Elsewhere => Heard::Elsewhere,
    };
    Ok((home, heard))
}

/// The repository that `gh` takes the folder for, as it does for all else about pull requests.
fn home_by(ask: Ask<'_>) -> Result<Home, Trouble> {
    let answer = ask(&["repo", "view", "--json", "nameWithOwner,url"])?.answer()?;
    let told: Value = serde_json::from_slice(&answer)?;
    let host = text(&told["url"])
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next());
    let repository = text(&told["nameWithOwner"]);
    match host {
        Some(host) if repository.contains('/') => Ok(Home {
            host: host.to_owned(),
            repository: repository.to_owned(),
        }),
        _ => Err(unclear()),
    }
}

fn latest(ask: Ask<'_>, home: &Home) -> Result<Heard, Trouble> {
    let what = format!(
        "pullRequests(first:{MOST},states:OPEN,orderBy:{{field:CREATED_AT,direction:DESC}})\
         {{totalCount nodes{{{FIELDS}}}}}"
    );
    let told = query(ask, home, "", &what, None)?;
    let list = &told["repository"]["pullRequests"];
    read_all(home, &told, list, &list["totalCount"])
}

fn one(ask: Ask<'_>, home: &Home, number: u32) -> Result<Heard, Trouble> {
    let what =
        format!("issueOrPullRequest(number:{number}){{__typename ...on PullRequest{{{FIELDS}}}}}");
    let told = query(ask, home, "", &what, None)?;
    let it = &told["repository"]["issueOrPullRequest"];
    Ok(match it["__typename"].as_str() {
        Some("PullRequest") => Heard::Pulls {
            pulls: vec![read(home, &told, it).ok_or_else(unclear)?],
            is_cut: false,
        },
        Some(_) => Heard::Issue(number),
        None => Heard::NoSuch(number),
    })
}

fn search(ask: Ask<'_>, home: &Home, words: &str) -> Result<Heard, Trouble> {
    let words: String = words.chars().take(MOST_WORDS).collect();
    let sought = format!(
        "repo:{} is:pr is:open sort:created-desc {words}",
        home.repository
    );
    let other = format!(
        "search(type:ISSUE,first:{MOST},query:$sought){{issueCount nodes{{...on PullRequest{{{FIELDS}}}}}}}"
    );
    let told = query(ask, home, &other, "", Some(&sought))?;
    let list = &told["search"];
    read_all(home, &told, list, &list["issueCount"])
}

/// The answer to `of_home`, asked of the repository, and to `other`.
fn query(
    ask: Ask<'_>,
    home: &Home,
    other: &str,
    of_home: &str,
    sought: Option<&str>,
) -> Result<Value, Trouble> {
    let (owner, name) = home.repository.split_once('/').ok_or_else(unclear)?;
    let takes = if sought.is_some() {
        ",$sought:String!"
    } else {
        ""
    };
    let query = format!(
        "query=query($owner:String!,$name:String!{takes})\
         {{repository(owner:$owner,name:$name){{viewerPermission {of_home}}}{other}}}"
    );
    let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
    let sought = sought.map(|sought| format!("sought={sought}"));
    let mut args = vec!["api", "graphql", "--hostname", &home.host, "-f", &query];
    args.extend(["-f", &owner, "-f", &name]);
    if let Some(sought) = &sought {
        args.extend(["-f", sought]);
    }
    let mut answer = ask(&args)?.answer_in_part()?;
    // That there is no such number is an answer too.
    let errors = answer["errors"].as_array().into_iter().flatten();
    let mut failures = errors.filter(|error| {
        let about = error["path"].as_array().and_then(|path| path.last());
        error["type"] != "NOT_FOUND" || about.is_none_or(|about| about != "issueOrPullRequest")
    });
    if let Some(failure) = failures.next() {
        return Err(Trouble::NoAnswer(text(&failure["message"]).to_owned()));
    }
    Ok(answer["data"].take())
}

fn read_all(home: &Home, told: &Value, list: &Value, count: &Value) -> Result<Heard, Trouble> {
    let nodes = list["nodes"].as_array().ok_or_else(unclear)?;
    // What the user typed can ask for other repositories.
    let pulls = nodes.iter().filter_map(|pull| read(home, told, pull));
    Ok(Heard::Pulls {
        pulls: pulls.collect(),
        is_cut: count.as_u64().unwrap_or_default() > nodes.len() as u64,
    })
}

fn read(home: &Home, told: &Value, pull: &Value) -> Option<Found> {
    let is_here = text(&pull["repository"]["nameWithOwner"]).eq_ignore_ascii_case(&home.repository);
    let is_fork = pull["isCrossRepository"].as_bool()?;
    let owner = pull["headRepositoryOwner"]["login"].as_str();
    let found = Found {
        start: PullStart {
            host: home.host.clone(),
            repository: home.repository.clone(),
            number: pull["number"].as_u64()?.try_into().ok()?,
            title: pull["title"].as_str()?.to_owned(),
            head: pull["headRefName"].as_str()?.to_owned(),
            base: pull["baseRefName"].as_str()?.to_owned(),
            fork: owner.filter(|_| is_fork).map(str::to_owned),
        },
        // GitHub calls an account that is gone so.
        author: pull["author"]["login"]
            .as_str()
            .unwrap_or("ghost")
            .to_owned(),
        is_draft: pull["isDraft"] == true,
        origin: Origin {
            ended: match pull["state"].as_str()? {
                "OPEN" => None,
                "MERGED" => Some(Ended::Merged),
                _ => Some(Ended::Closed),
            },
            is_fork,
            is_own: pull["viewerDidAuthor"] == true,
            can_write: matches!(
                told["repository"]["viewerPermission"].as_str(),
                Some("ADMIN" | "MAINTAIN" | "WRITE")
            ),
            lets_others_push: pull["maintainerCanModify"] == true,
        },
    };
    is_here.then_some(found)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn unclear() -> Trouble {
    Trouble::NoAnswer(String::new())
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;
    use crate::github::tests::output;

    pub(crate) fn home() -> Home {
        Home {
            host: "github.com".into(),
            repository: "o/r".into(),
        }
    }

    /// As GitHub tells of an open one from a fork.
    fn told(number: u32) -> Value {
        json!({
            "__typename": "PullRequest", "number": number, "title": "Fix the keys",
            "isDraft": false, "state": "OPEN", "isCrossRepository": true,
            "viewerDidAuthor": false, "maintainerCanModify": true, "headRefName": "keys",
            "baseRefName": "main", "author": {"login": "guest"},
            "headRepositoryOwner": {"login": "guest"}, "repository": {"nameWithOwner": "o/r"},
        })
    }

    pub(crate) fn found(number: u32) -> Found {
        let told = json!({"repository": {"viewerPermission": "WRITE"}, "pull": self::told(number)});
        read(&home(), &told, &told["pull"]).unwrap()
    }

    /// What is heard if `gh` ends with `code` and says `answer`, and what it was asked.
    fn hears(typed: &str, code: i32, answer: &Value) -> (Result<Heard, Trouble>, Vec<String>) {
        let mut asked = Vec::new();
        let heard = find_by(
            &mut |args| {
                asked = args.iter().map(|arg| (*arg).to_owned()).collect();
                Ok(output(code, &answer.to_string(), "refused"))
            },
            Some(home()),
            typed,
        );
        (heard.map(|(_, heard)| heard), asked)
    }

    #[test]
    fn the_repository_is_the_one_that_gh_takes_it_for() {
        let mut asked = Vec::new();
        let (home, _) = find_by(
            &mut |args| {
                asked.push(args.join(" "));
                Ok(match args[0] {
                    "repo" => output(
                        0,
                        r#"{"nameWithOwner":"o/r","url":"https://git.example.com/o/r"}"#,
                        "",
                    ),
                    _ => output(
                        0,
                        r#"{"data":{"repository":{"pullRequests":{"totalCount":0,"nodes":[]}}}}"#,
                        "",
                    ),
                })
            },
            None,
            "",
        )
        .unwrap();
        assert_eq!(home.host, "git.example.com");
        assert_eq!(asked[0], "repo view --json nameWithOwner,url");
        assert!(asked[1].starts_with("api graphql --hostname git.example.com -f query=query("));
    }

    #[test]
    fn the_latest_are_listed_with_what_matters() {
        let answer = json!({"data": {"repository": {
            "viewerPermission": "WRITE",
            "pullRequests": {"totalCount": 2, "nodes": [told(12)]},
        }}});
        let (heard, asked) = hears("", 0, &answer);
        let pulls = vec![found(12)];
        assert_eq!(
            heard,
            Ok(Heard::Pulls {
                pulls,
                is_cut: true
            })
        );
        assert!(!asked.iter().any(|arg| arg.contains("merge")));
        let found = found(12);
        assert_eq!(found.start.fork.as_deref(), Some("guest"));
        assert!(found.origin.needs_agreement() && found.origin.can_push());
    }

    #[test]
    fn a_number_can_be_a_pull_request_an_issue_or_nothing() {
        let hears = |code, it: Value, errors: Value| {
            let repository = json!({"viewerPermission": "WRITE", "issueOrPullRequest": it});
            let answer = json!({"data": {"repository": repository}, "errors": errors});
            hears("#12", code, &answer).0
        };
        let pulls = vec![found(12)];
        let pull = Heard::Pulls {
            pulls,
            is_cut: false,
        };
        assert_eq!(hears(0, told(12), json!([])), Ok(pull));
        let issue = json!({"__typename": "Issue"});
        assert_eq!(hears(0, issue, json!([])), Ok(Heard::Issue(12)));
        let path = json!(["repository", "issueOrPullRequest"]);
        let none = json!([{"type": "NOT_FOUND", "path": path, "message": "none"}]);
        assert_eq!(hears(1, Value::Null, none), Ok(Heard::NoSuch(12)));
        let refused = json!([{"type": "FORBIDDEN", "path": path, "message": "not you"}]);
        let trouble = Trouble::NoAnswer("not you".into());
        assert_eq!(hears(1, Value::Null, refused), Err(trouble));
    }

    #[test]
    fn a_search_stays_in_the_repository() {
        let mut other = told(13);
        other["repository"]["nameWithOwner"] = "o/other".into();
        let answer = json!({"data": {
            "repository": {"viewerPermission": "WRITE"},
            "search": {"issueCount": 2, "nodes": [told(12), other, {}]},
        }});
        let (heard, asked) = hears("menu repo:o/other", 0, &answer);
        let pulls = vec![found(12)];
        assert_eq!(
            heard,
            Ok(Heard::Pulls {
                pulls,
                is_cut: false
            })
        );
        let sought = "sought=repo:o/r is:pr is:open sort:created-desc menu repo:o/other";
        assert_eq!(asked.last().unwrap(), sought);
        assert!(
            !asked
                .iter()
                .any(|arg| arg.starts_with("query=") && arg.contains("menu"))
        );
    }

    #[test]
    fn nothing_is_asked_for_an_address_elsewhere() {
        let (heard, asked) = hears("https://github.com/o/other/pull/1", 0, &Value::Null);
        assert_eq!((heard, asked.len()), (Ok(Heard::Elsewhere), 0));
    }
}

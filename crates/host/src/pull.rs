// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is in a pull request, as GitHub tells it, and when to ask again.
//!
//! Others wrote nearly all of these texts. They are made visible and cut to a size here, once, so
//! that whatever takes them from here has the same.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use redshift_core::address::is_page;
use redshift_core::pull::{Facts, Hurdle, Method, Methods, PullRef, Rights, Standing, Verdict};
use redshift_core::text::{visible, without_comments, without_tags, without_unused_names};
use redshift_core::watch::{Ended, Seen};
use serde_json::Value;

use crate::checks::{self, Check, Outcome, one_line};
use crate::github::{Output, RESERVE, Trouble};
use crate::watch::{invalid, is_cut, nodes, text};

pub(crate) mod log;
pub(crate) mod merge;
pub(crate) mod reply;
pub(crate) mod rerun;

use self::log::{Excerpt, Log};
use self::merge::{Deed, Stage, Write};

/// Between two looks at one pull request.
const INTERVAL: Duration = Duration::from_secs(30);
/// The same while GitHub finds out whether it can be merged, for so many looks.
const CHECKING_INTERVAL: Duration = Duration::from_secs(5);
const CHECKING_LOOKS: u32 = 3;
/// The longest that failed looks make the interval.
const LONGEST_INTERVAL: Duration = Duration::from_mins(5);
/// Without a look after GitHub said that there were too many.
const LIMIT_PAUSE: Duration = Duration::from_mins(15);

/// Characters of the description that are kept.
const MOST_DESCRIPTION: usize = 20_000;
/// Characters of a comment that are kept.
const MOST_COMMENT: usize = 10_000;
/// Characters of all these texts together.
const MOST_TEXTS: usize = 400_000;

/// Runs `gh` with these arguments.
pub(crate) type Ask<'a> = &'a mut dyn FnMut(&[&str]) -> Result<Output, Trouble>;

/// What a list of pull requests needs of each, as fields of GitHub's `PullRequest`. The number is a
/// part of the text, so that one question can ask for several.
pub(crate) fn summary_fields(number: u32) -> String {
    format!(
        "number title url state isDraft isCrossRepository headRefName headRefOid baseRefName
        mergeStateStatus reviewDecision isMergeQueueEnabled viewerDidAuthor
        author {{ login }} headRepositoryOwner {{ login }}
        autoMergeRequest {{ enabledAt }}
        baseRepository {{
          nameWithOwner viewerPermission viewerDefaultMergeMethod deleteBranchOnMerge
          mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed
        }}
        closingIssuesReferences(first: 20) {{ nodes {{ number repository {{ nameWithOwner }} }} }}
        baseRef {{
          refUpdateRule {{
            requiredStatusCheckContexts requiresConversationResolution requiresLinearHistory
          }}
          rules(first: 100) {{ nodes {{ type parameters {{
            ... on RequiredStatusChecksParameters {{ requiredStatusChecks {{ context }} }}
            ... on PullRequestParameters {{ requiredReviewThreadResolution allowedMergeMethods }}
          }} }} }}
        }}
        lastCommit: commits(last: 1) {{ totalCount nodes {{ commit {{ oid statusCheckRollup {{
          contexts(first: 100) {{
            totalCount
            checkRunCountsByState {{ state count }} statusContextCountsByState {{ state count }}
            nodes {{
              __typename
              ... on CheckRun {{
                name status conclusion startedAt detailsUrl
                isRequired(pullRequestNumber: {number})
                checkSuite {{ workflowRun {{ workflow {{ name }} }} }}
              }}
              ... on StatusContext {{
                context state targetUrl startedAt: createdAt
                isRequired(pullRequestNumber: {number})
              }}
            }}
          }}
        }} }} }} }}
        opinions: latestOpinionatedReviews(last: 50) {{ nodes {{ state author {{ login }} }} }}
        resolutions: reviewThreads(last: 100) {{ totalCount nodes {{ isResolved }} }}"
    )
}

const TEXT_FIELDS: &str = "id isMinimized body url createdAt lastEditedAt viewerDidAuthor
    author { __typename login } editor { __typename login }";

fn question(number: u32) -> String {
    let summary = summary_fields(number);
    format!(
        "query($owner: String!, $name: String!) {{
          rateLimit {{ remaining }}
          repository(owner: $owner, name: $name) {{ pullRequest(number: {number}) {{
            {summary}
            id locked body
            headRef {{ associatedPullRequests(first: 20, states: OPEN) {{ nodes {{
              number title baseRefName repository {{ nameWithOwner }}
            }} }} }}
            commits(last: 50) {{ totalCount nodes {{ commit {{
              oid messageHeadline committedDate author {{ name user {{ login }} }}
            }} }} }}
            reviewThreads(last: 50) {{ totalCount nodes {{
              id isResolved isOutdated path line
              viewerCanReply viewerCanResolve viewerCanUnresolve
              comments(last: 20) {{ totalCount nodes {{ state {TEXT_FIELDS} }} }}
            }} }}
            reviews(last: 50) {{ totalCount nodes {{ state {TEXT_FIELDS} }} }}
            comments(last: 50) {{ totalCount nodes {{ {TEXT_FIELDS} }} }}
          }} }}
        }}"
    )
}

/// The part of a list that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed<T> {
    pub(crate) items: Vec<T>,
    /// GitHub has more.
    pub(crate) is_cut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opinion {
    Approved,
    ChangesRequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) number: u32,
    pub(crate) title: String,
    pub(crate) url: Option<String>,
    /// Empty if the account is gone, as everywhere here.
    pub(crate) author: String,
    /// With its owner if it is in a fork, as in `owner:branch`.
    pub(crate) head: String,
    pub(crate) base: String,
    /// The last commit.
    pub(crate) commit: String,
    pub(crate) merging: Facts,
    /// GitHub merges it as soon as its rules allow.
    pub(crate) merges_itself: bool,
    /// The worst first.
    pub(crate) checks: Listed<Check>,
    /// Failed checks among those that were not read.
    pub(crate) unread_failures: u64,
    /// What each reviewer said last.
    pub(crate) opinions: Listed<(String, Opinion)>,
    pub(crate) methods: Methods,
    /// If GitHub told.
    pub(crate) commit_count: Option<u64>,
    /// Threads that are not resolved, among those that were read.
    pub(crate) unresolved: usize,
    pub(crate) more_threads: bool,
    /// Issues that the merge closes, as in `#12` or `owner/name#12`.
    pub(crate) closes: Vec<String>,
    /// GitHub deletes the branch after the merge.
    pub(crate) deletes_head: bool,
}

/// A text that somebody else wrote, in Markdown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Words {
    pub(crate) text: String,
    /// GitHub has more of it.
    pub(crate) is_cut: bool,
    /// Parts that GitHub does not show were left out.
    pub(crate) had_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Comment {
    pub(crate) id: String,
    pub(crate) author: String,
    /// The accounts of all who wrote it. `None` if one of them is gone or is no person.
    pub(crate) writers: Option<Vec<String>>,
    pub(crate) url: Option<String>,
    /// As GitHub writes a time, which sorts as text.
    pub(crate) written: String,
    pub(crate) is_edited: bool,
    /// The user wrote it.
    pub(crate) is_own: bool,
    /// Somebody hid it on GitHub.
    pub(crate) is_folded: bool,
    pub(crate) words: Words,
}

/// What the user can do in a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Allowed {
    pub(crate) reply: bool,
    pub(crate) resolve: bool,
    pub(crate) unresolve: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Thread {
    pub(crate) id: String,
    pub(crate) path: String,
    pub(crate) line: Option<u64>,
    pub(crate) is_resolved: bool,
    /// The code it is about has changed.
    pub(crate) is_outdated: bool,
    pub(crate) allows: Allowed,
    pub(crate) comments: Listed<Comment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Commit {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) author: String,
    pub(crate) written: String,
}

/// Another pull request from the same branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Other {
    pub(crate) number: u32,
    pub(crate) title: String,
    pub(crate) base: String,
    /// As in `owner/name`.
    pub(crate) repository: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    /// That of GitHub.
    pub(crate) id: String,
    /// Only people who can write to the repository can comment.
    pub(crate) is_locked: bool,
    pub(crate) summary: Summary,
    pub(crate) description: Words,
    /// The latest first.
    pub(crate) commits: Listed<Commit>,
    /// Those that still ask for something first.
    pub(crate) threads: Listed<Thread>,
    /// Comments on the whole, and what reviews say besides their threads, the latest last.
    pub(crate) comments: Listed<Comment>,
    /// Open ones from the same branch.
    pub(crate) others: Vec<Other>,
}

pub(crate) struct Looked {
    pub(crate) result: Result<Content, Trouble>,
    /// GitHub was asked too much, or nearly so.
    pub(crate) is_limited: bool,
}

pub(crate) fn look(ask: Ask<'_>, pull: &PullRef) -> Looked {
    let mut is_limited = false;
    let result = answer(ask, pull).and_then(|answer| {
        let remaining = answer["data"]["rateLimit"]["remaining"].as_u64();
        is_limited = remaining.is_some_and(|left| left < RESERVE);
        is_limited |= errors(&answer).any(|error| error["type"] == "RATE_LIMITED");
        let pull = &answer["data"]["repository"]["pullRequest"];
        match errors(&answer).next() {
            Some(error) if pull.is_null() => {
                Err(Trouble::NoAnswer(text(&error["message"]).to_owned()))
            }
            _ => Ok(Content::read(pull, &gaps(&answer))?),
        }
    });
    if let Err(trouble) = &result {
        is_limited |= trouble.is_limit();
    }
    Looked { result, is_limited }
}

fn answer(ask: Ask<'_>, pull: &PullRef) -> Result<Value, Trouble> {
    let (owner, name) = pull.repository.split_once('/').ok_or_else(invalid)?;
    let output = ask(&[
        "api",
        "graphql",
        "--hostname",
        &pull.host,
        "-f",
        &format!("query={}", question(pull.number)),
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={name}"),
    ])?;
    output.answer_in_part()
}

fn errors(answer: &Value) -> impl Iterator<Item = &Value> {
    answer["errors"].as_array().into_iter().flatten()
}

/// The fields of the pull request that GitHub did not tell in full, as when the user may not see a
/// part. An empty name is an error that says nothing of its place.
fn gaps(answer: &Value) -> BTreeSet<&str> {
    let paths = errors(answer).map(|error| &error["path"]);
    paths
        .filter(|path| path[0] != "rateLimit")
        .map(|path| text(&path[2]))
        .collect()
}

/// Fields that say nothing about merging.
const APART: [&str; 12] = [
    "title",
    "url",
    "body",
    "author",
    "headRepositoryOwner",
    "headRef",
    "closingIssuesReferences",
    "locked",
    "commits",
    "reviewThreads",
    "reviews",
    "comments",
];

impl Summary {
    /// Of the fields that `summary_fields` asks for, without `gaps`.
    pub(crate) fn read(pull: &Value, gaps: &BTreeSet<&str>) -> std::io::Result<Self> {
        let number = pull["number"].as_u64().and_then(|n| u32::try_from(n).ok());
        let commit = pull["headRefOid"].as_str().ok_or_else(invalid)?;
        let ended = match pull["state"].as_str().ok_or_else(invalid)? {
            "OPEN" => None,
            "MERGED" => Some(Ended::Merged),
            _ => Some(Ended::Closed),
        };
        let checked = nodes(&pull["lastCommit"])
            .next_back()
            .map(|node| &node["commit"])
            // Checks of another commit say nothing about this one.
            .filter(|checked| checked["oid"] == commit);
        let contexts = checked.map_or(&Value::Null, |it| &it["statusCheckRollup"]["contexts"]);
        let mut found = checks::read(nodes(contexts), |check| {
            text(&check["checkSuite"]["workflowRun"]["workflow"]["name"])
        });
        found.sort_by_key(|check| rank(check.outcome));
        for check in &mut found {
            check.name = visible(&check.name).into_owned();
            check.url = web_address(&check.url).unwrap_or_default();
        }
        let checks = Listed {
            items: found,
            is_cut: is_cut(contexts) || gaps.contains("lastCommit"),
        };
        let opinions = nodes(&pull["opinions"])
            .filter_map(|review| {
                let opinion = match text(&review["state"]) {
                    "APPROVED" => Opinion::Approved,
                    "CHANGES_REQUESTED" => Opinion::ChangesRequested,
                    _ => return None,
                };
                Some((label(&review["author"]["login"]), opinion))
            })
            .collect();
        let opinions = Listed {
            items: opinions,
            is_cut: gaps.contains("opinions"),
        };
        let permission = pull["baseRepository"]["viewerPermission"].as_str();
        let merging = Facts {
            ended,
            is_draft: pull["isDraft"] == true,
            verdict: if checked.is_some() {
                verdict(text(&pull["mergeStateStatus"]))
            } else {
                Verdict::Unknown
            },
            is_partial: gaps.iter().any(|gap| !APART.contains(gap)),
            has_queue: pull["isMergeQueueEnabled"] == true,
            rights: Rights {
                can_write: permission.map(|it| matches!(it, "ADMIN" | "MAINTAIN" | "WRITE")),
                is_author: pull["viewerDidAuthor"] == true,
            },
            hurdles: hurdles(pull, contexts, &checks, &opinions.items),
        };
        let branch = label(&pull["headRefName"]);
        Ok(Self {
            number: number.ok_or_else(invalid)?,
            title: label(&pull["title"]),
            url: web_address(text(&pull["url"])),
            author: label(&pull["author"]["login"]),
            head: if pull["isCrossRepository"] == true {
                format!("{}:{branch}", label(&pull["headRepositoryOwner"]["login"]))
            } else {
                branch
            },
            base: label(&pull["baseRefName"]),
            commit: commit.to_owned(),
            merging,
            merges_itself: pull["autoMergeRequest"].is_object(),
            unread_failures: unread_failures(contexts),
            checks,
            opinions,
            methods: methods(pull),
            commit_count: pull["lastCommit"]["totalCount"].as_u64(),
            unresolved: nodes(&pull["resolutions"])
                .filter(|thread| thread["isResolved"] == false)
                .count(),
            more_threads: is_cut(&pull["resolutions"]),
            closes: closes(pull),
            // It leaves those of forks.
            deletes_head: pull["baseRepository"]["deleteBranchOnMerge"] == true
                && pull["isCrossRepository"] == false,
        })
    }
}

fn methods(pull: &Value) -> Methods {
    let method = |name: &Value| match text(name) {
        "MERGE" => Some(Method::Merge),
        "SQUASH" => Some(Method::Squash),
        "REBASE" => Some(Method::Rebase),
        _ => None,
    };
    let repository = &pull["baseRepository"];
    let in_repository = [
        ("mergeCommitAllowed", Method::Merge),
        ("squashMergeAllowed", Method::Squash),
        ("rebaseMergeAllowed", Method::Rebase),
    ];
    let in_repository = in_repository.iter();
    let in_repository: Vec<_> = in_repository
        .filter(|(name, _)| repository[name] == true)
        .map(|(_, method)| *method)
        .collect();
    let rules = || nodes(&pull["baseRef"]["rules"]);
    let of_rules: Vec<Vec<_>> = rules()
        .filter_map(|rule| rule["parameters"]["allowedMergeMethods"].as_array())
        .map(|names| names.iter().filter_map(method).collect())
        .collect();
    let linear = pull["baseRef"]["refUpdateRule"]["requiresLinearHistory"] == true
        || rules().any(|rule| rule["type"] == "REQUIRED_LINEAR_HISTORY");
    let preferred = method(&repository["viewerDefaultMergeMethod"]);
    Methods::new(&in_repository, &of_rules, linear, preferred)
}

fn closes(pull: &Value) -> Vec<String> {
    let here = &pull["baseRepository"]["nameWithOwner"];
    nodes(&pull["closingIssuesReferences"])
        .filter_map(|issue| {
            let number = issue["number"].as_u64()?;
            let repository = &issue["repository"]["nameWithOwner"];
            Some(if repository == here {
                format!("#{number}")
            } else {
                format!("{}#{number}", label(repository))
            })
        })
        .collect()
}

fn rank(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Failed => 0,
        Outcome::Held => 1,
        Outcome::Pending => 2,
        Outcome::Passed => 3,
    }
}

fn verdict(status: &str) -> Verdict {
    match status {
        "CLEAN" | "HAS_HOOKS" | "UNSTABLE" => Verdict::Allowed,
        "BLOCKED" => Verdict::Blocked,
        "BEHIND" => Verdict::Behind,
        "DIRTY" => Verdict::Conflicts,
        _ => Verdict::Unknown,
    }
}

/// GitHub counts all checks, also those that it was not asked to list.
fn unread_failures(contexts: &Value) -> u64 {
    if !is_cut(contexts) {
        return 0;
    }
    let has_failed = |state: &Value| checks::result_of(text(state)) == Outcome::Failed;
    let all: u64 = ["checkRunCountsByState", "statusContextCountsByState"]
        .iter()
        .filter_map(|counts| contexts[counts].as_array())
        .flatten()
        .filter(|count| has_failed(&count["state"]))
        .filter_map(|count| count["count"].as_u64())
        .sum();
    let read = nodes(contexts)
        .filter(|check| has_failed(&check["conclusion"]) || has_failed(&check["state"]))
        .count();
    all.saturating_sub(read as u64)
}

/// What the rules of the base branch are known to wait for.
fn hurdles(
    pull: &Value,
    contexts: &Value,
    checks: &Listed<Check>,
    opinions: &[(String, Opinion)],
) -> Vec<Hurdle> {
    // A branch can have rules of the old kind and of the new.
    let old = &pull["baseRef"]["refUpdateRule"];
    let new = || nodes(&pull["baseRef"]["rules"]).map(|rule| &rule["parameters"]);
    let of = |outcome| {
        let checks = checks.items.iter();
        checks
            .filter(|check| check.required && check.outcome == outcome)
            .map(|check| check.name.clone())
            .collect()
    };
    let begun: BTreeSet<&str> = nodes(contexts)
        .filter_map(|check| check["name"].as_str().or_else(|| check["context"].as_str()))
        .collect();
    let old_names = old["requiredStatusCheckContexts"].as_array();
    let missing: BTreeSet<&str> = new()
        .filter_map(|rule| rule["requiredStatusChecks"].as_array())
        .flatten()
        .map(|check| &check["context"])
        .chain(old_names.into_iter().flatten())
        .filter_map(Value::as_str)
        // It may be one of those that were not read.
        .filter(|name| !checks.is_cut && !begun.contains(name))
        .collect();
    let requested = opinions
        .iter()
        .filter(|(_, opinion)| *opinion == Opinion::ChangesRequested)
        .map(|(reviewer, _)| reviewer.clone())
        .collect();
    let decision = text(&pull["reviewDecision"]);
    let has_to_resolve = old["requiresConversationResolution"] == true
        || new().any(|rule| rule["requiredReviewThreadResolution"] == true);
    let unresolved = nodes(&pull["resolutions"])
        .filter(|thread| has_to_resolve && thread["isResolved"] == false)
        .count();

    let mut hurdles = vec![
        Hurdle::Failed(of(Outcome::Failed)),
        Hurdle::Held(of(Outcome::Held)),
        Hurdle::Running(of(Outcome::Pending)),
        Hurdle::Missing(missing.into_iter().map(label_of).collect()),
    ];
    hurdles.retain(|hurdle| {
        !matches!(hurdle, Hurdle::Failed(names) | Hurdle::Held(names)
            | Hurdle::Running(names) | Hurdle::Missing(names) if names.is_empty())
    });
    match decision {
        "CHANGES_REQUESTED" => hurdles.push(Hurdle::ChangesRequested(requested)),
        "REVIEW_REQUIRED" => hurdles.push(Hurdle::LacksApproval),
        _ => {}
    }
    if let Ok(unresolved @ 1..) = u32::try_from(unresolved) {
        hurdles.push(Hurdle::Unresolved(unresolved));
    }
    hurdles
}

impl Content {
    pub(crate) fn read(pull: &Value, gaps: &BTreeSet<&str>) -> std::io::Result<Self> {
        let summary = Summary::read(pull, gaps)?;
        let mut room = Room { left: MOST_TEXTS };
        let mut description = room.words(text(&pull["body"]), MOST_DESCRIPTION);
        description.is_cut |= gaps.contains("body");
        let is_cut = |list: &str| is_cut(&pull[list]) || gaps.contains(list);
        let mut threads: Vec<&Value> = nodes(&pull["reviewThreads"]).collect();
        threads.sort_by_key(|thread| (thread["isResolved"] == true, thread["isOutdated"] == true));
        let threads = threads
            .into_iter()
            .map(|thread| Thread::read(thread, &mut room))
            .filter(|thread| !thread.comments.items.is_empty())
            .collect();
        let mut comments: Vec<&Value> = nodes(&pull["comments"])
            .chain(nodes(&pull["reviews"]).filter(|review| review["state"] != "PENDING"))
            .filter(|comment| !text(&comment["body"]).trim().is_empty())
            .collect();
        // Should there not be room for all, the latest count.
        comments.sort_by_key(|comment| Reverse(text(&comment["createdAt"])));
        let mut comments: Vec<_> = comments
            .into_iter()
            .map(|comment| Comment::read(comment, &mut room))
            .collect();
        comments.reverse();
        let others = nodes(&pull["headRef"]["associatedPullRequests"]);
        let others = others
            .filter_map(Other::read)
            .filter(|other| other.number != summary.number || !other.is_in(&pull["url"]));
        Ok(Self {
            id: text(&pull["id"]).to_owned(),
            is_locked: pull["locked"] == true,
            others: others.collect(),
            summary,
            description,
            commits: Listed {
                items: nodes(&pull["commits"]).rev().map(Commit::read).collect(),
                is_cut: is_cut("commits"),
            },
            threads: Listed {
                items: threads,
                is_cut: is_cut("reviewThreads"),
            },
            comments: Listed {
                items: comments,
                is_cut: is_cut("comments") || is_cut("reviews"),
            },
        })
    }
}

impl Other {
    fn read(pull: &Value) -> Option<Self> {
        let number = pull["number"].as_u64()?;
        Some(Self {
            number: u32::try_from(number).ok()?,
            title: label(&pull["title"]),
            base: label(&pull["baseRefName"]),
            repository: pull["repository"]["nameWithOwner"].as_str()?.to_owned(),
        })
    }

    /// Whether the pull request at `address` is in the same repository.
    fn is_in(&self, address: &Value) -> bool {
        text(address).contains(&format!("/{}/pull/", self.repository))
    }
}

impl Commit {
    fn read(node: &Value) -> Self {
        let commit = &node["commit"];
        let author = &commit["author"];
        Self {
            id: text(&commit["oid"]).to_owned(),
            title: label(&commit["messageHeadline"]),
            // Without an account, by the name in the commit.
            author: match author["user"]["login"].as_str() {
                Some(login) => label_of(login),
                None => label(&author["name"]),
            },
            written: text(&commit["committedDate"]).to_owned(),
        }
    }
}

impl Thread {
    /// The file and the line.
    pub(crate) fn place(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}", self.path),
            None => self.path.clone(),
        }
    }

    fn read(thread: &Value, room: &mut Room) -> Self {
        let comments = &thread["comments"];
        Self {
            id: text(&thread["id"]).to_owned(),
            path: label(&thread["path"]),
            line: thread["line"].as_u64(),
            is_resolved: thread["isResolved"] == true,
            is_outdated: thread["isOutdated"] == true,
            allows: Allowed {
                reply: thread["viewerCanReply"] == true,
                resolve: thread["viewerCanResolve"] == true,
                unresolve: thread["viewerCanUnresolve"] == true,
            },
            comments: Listed {
                items: nodes(comments)
                    // The user's own that is not sent yet.
                    .filter(|comment| comment["state"] != "PENDING")
                    .map(|comment| Comment::read(comment, room))
                    .collect(),
                is_cut: is_cut(comments),
            },
        }
    }
}

impl Comment {
    /// There is something to read, and nobody hid it.
    pub(crate) fn can_quote(&self) -> bool {
        !self.words.text.is_empty() && !self.is_folded
    }

    /// What stands by itself, as the text of an issue, with up to `most` characters.
    pub(crate) fn alone(value: &Value, most: usize) -> Self {
        Self::read_up_to(value, &mut Room { left: most }, most)
    }

    fn read(comment: &Value, room: &mut Room) -> Self {
        Self::read_up_to(comment, room, MOST_COMMENT)
    }

    fn read_up_to(comment: &Value, room: &mut Room, most: usize) -> Self {
        Self {
            id: text(&comment["id"]).to_owned(),
            author: label(&comment["author"]["login"]),
            writers: writers(comment),
            url: web_address(text(&comment["url"])),
            written: text(&comment["createdAt"]).to_owned(),
            is_edited: comment["lastEditedAt"].is_string(),
            is_own: comment["viewerDidAuthor"] == true,
            is_folded: comment["isMinimized"] == true,
            words: room.words(text(&comment["body"]), most),
        }
    }
}

fn writers(comment: &Value) -> Option<Vec<String>> {
    let login = |person: &Value| {
        let login = person["login"].as_str()?;
        (person["__typename"] == "User").then(|| login.to_owned())
    };
    let mut all = vec![login(&comment["author"])?];
    if comment["lastEditedAt"].is_string() {
        all.push(login(&comment["editor"])?);
    }
    Some(all)
}

impl Words {
    /// What is shown of a comment with this text.
    pub(crate) fn of_comment(body: &str) -> Self {
        Room { left: MOST_TEXTS }.words(body, MOST_COMMENT)
    }
}

/// How much text there may still be.
struct Room {
    left: usize,
}

impl Room {
    fn words(&mut self, body: &str, most: usize) -> Words {
        let uncommented = without_comments(body);
        let body = uncommented.as_deref().unwrap_or(body);
        let shown = without_unused_names(body);
        let had_hidden = uncommented.is_some() || shown.is_some();
        let body = without_tags(shown.as_deref().unwrap_or(body)).replace("\r\n", "\n");
        let body = body.trim();
        let kept: String = body.chars().take(most.min(self.left)).collect();
        self.left -= kept.chars().count();
        Words {
            is_cut: kept.len() < body.len(),
            text: visible(&kept).into_owned(),
            had_hidden,
        }
    }
}

fn label(value: &Value) -> String {
    label_of(text(value))
}

/// A name or a title that others chose.
fn label_of(text: &str) -> String {
    visible(&one_line(text)).into_owned()
}

/// `address` if it leads to a page. Whoever reports a check chooses its address, and one of another
/// kind could start any app.
fn web_address(address: &str) -> Option<String> {
    is_page(address).then(|| address.to_owned())
}

/// A time as GitHub writes it (`2026-11-25T01:02:03Z`), in seconds since 1970.
pub(crate) fn seconds_of(time: &str) -> Option<f64> {
    let number = |range: std::ops::Range<usize>| time.get(range)?.parse::<i32>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    // A year that begins in March has its leap day at the end.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    let seconds = number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?;
    Some(f64::from(days - 719_469) * 86_400.0 + f64::from(seconds))
}

/// A pull request that is looked at again and again, with what the last answer of GitHub was.
pub(crate) struct View {
    pull: PullRef,
    pub(crate) content: Option<Rc<Content>>,
    /// Why the last look brought nothing. What was there before stays.
    pub(crate) trouble: Option<Trouble>,
    /// `None` while GitHub is asked, and once the pull request has ended.
    next: Option<Instant>,
    is_asking: bool,
    /// What GitHub is asked now may be from before something was written there.
    is_outdated: bool,
    /// So may be what was read, as nothing was heard since.
    pub(crate) is_old: bool,
    failures: u32,
    /// Looks in a row at which GitHub was still finding out.
    checking: u32,
    /// The commit that the user saw last.
    seen: Option<String>,
    /// That of one check, by its address, as long as it is open.
    log: Option<(String, Log)>,
}

/// What came since the user looked last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    Commits(usize),
    /// The commits are others, or too many came to tell.
    Unclear,
}

impl View {
    fn new(pull: PullRef, now: Instant) -> Self {
        Self {
            pull,
            content: None,
            trouble: None,
            next: Some(now),
            is_asking: false,
            is_outdated: false,
            is_old: false,
            failures: 0,
            checking: 0,
            seen: None,
            log: None,
        }
    }

    pub(crate) fn log(&self) -> Option<&(String, Log)> {
        self.log.as_ref()
    }

    pub(crate) fn news(&self) -> Option<News> {
        let (seen, content) = (self.seen.as_ref()?, self.content.as_ref()?);
        if *seen == content.summary.commit {
            return None;
        }
        let commits = &content.commits.items;
        let newer = commits.iter().position(|commit| commit.id == *seen);
        Some(newer.map_or(News::Unclear, News::Commits))
    }

    fn is_of(&self, pull: &PullRef) -> bool {
        self.pull == *pull
    }

    /// Looks as soon as possible, unless GitHub is asked now.
    fn hurry(&mut self, now: Instant) {
        if !self.is_asking {
            self.next = Some(now);
        }
    }

    /// The pull request to look at now, if it is time. The answer is told with `heard`.
    fn begin(&mut self, now: Instant) -> Option<PullRef> {
        self.next.take_if(|next| *next <= now)?;
        self.is_asking = true;
        Some(self.pull.clone())
    }

    /// Something was written to GitHub.
    fn look_anew(&mut self, now: Instant) {
        self.is_outdated = self.is_asking;
        self.is_old = true;
        self.next = (!self.is_asking).then_some(now);
    }

    /// Ignores the answer about another pull request, which was shown when it was asked for.
    fn heard(&mut self, pull: &PullRef, looked: Looked, now: Instant) {
        if *pull != self.pull {
            return;
        }
        self.is_asking = false;
        if std::mem::take(&mut self.is_outdated) {
            self.next = Some(now);
            return;
        }
        let mut wait = match looked.result {
            Ok(content) => {
                let standing = content.summary.merging.standing();
                let seen = &mut self.seen;
                seen.get_or_insert_with(|| content.summary.commit.clone());
                let checks = &content.summary.checks.items;
                self.log
                    .take_if(|(page, _)| !checks.iter().any(|check| check.url == *page));
                // What is the same stays the one that the screens have.
                if self.content.as_deref() != Some(&content) {
                    self.content = Some(Rc::new(content));
                }
                self.trouble = None;
                self.is_old = false;
                self.failures = 0;
                if let Standing::Ended(_) = standing {
                    return;
                }
                self.checking = match standing {
                    Standing::Checking => self.checking.saturating_add(1),
                    _ => 0,
                };
                if (1..=CHECKING_LOOKS).contains(&self.checking) {
                    CHECKING_INTERVAL
                } else {
                    INTERVAL
                }
            }
            Err(trouble) => {
                // The other troubles are the user's to end, and cost GitHub nothing.
                self.failures = match trouble {
                    Trouble::NoAnswer(_) => self.failures.saturating_add(1),
                    Trouble::Missing | Trouble::SignedOut => 0,
                };
                self.trouble = Some(trouble);
                let slower = INTERVAL.saturating_mul(1 << self.failures.min(8));
                slower.min(LONGEST_INTERVAL)
            }
        };
        if looked.is_limited {
            wait = LIMIT_PAUSE;
        }
        self.next = Some(now + wait);
    }
}

/// What is looked at, by session. The limit of GitHub is one for all of a host.
#[derive(Default)]
pub(crate) struct Views {
    by_session: HashMap<String, View>,
    /// The hosts that are left alone, until then.
    rests: HashMap<String, Instant>,
    /// What the user has GitHub change, or what came of it, by session.
    writes: HashMap<String, Write>,
    /// Addresses of failed checks that the user had run again since the app began. GitHub may list
    /// them as the last ones for a while, and gives others to those that run.
    reran: HashSet<String>,
}

impl Views {
    /// What was read of this pull request.
    pub(crate) fn get(&self, session: &str, pull: &PullRef) -> Option<&View> {
        self.by_session.get(session).filter(|view| view.is_of(pull))
    }

    pub(crate) fn content(&self, session: &str) -> Option<&Content> {
        self.by_session.get(session)?.content.as_deref()
    }

    pub(crate) fn rests(&self, host: &str, now: Instant) -> bool {
        self.rests.get(host).is_some_and(|end| now < *end)
    }

    /// Whether to look at the session's pull request now. The answer is told with `heard`.
    pub(crate) fn begin(&mut self, session: &str, pull: &PullRef, now: Instant) -> bool {
        if self.get(session, pull).is_none() {
            let view = View::new(pull.clone(), now);
            self.by_session.insert(session.to_owned(), view);
        }
        let rests = self.rests(&pull.host, now);
        let view = self.by_session.get_mut(session).filter(|_| !rests);
        view.is_some_and(|view| view.begin(now).is_some())
    }

    pub(crate) fn heard(&mut self, session: &str, pull: &PullRef, looked: Looked, now: Instant) {
        if looked.is_limited {
            self.rests.insert(pull.host.clone(), now + LIMIT_PAUSE);
        }
        if let Some(view) = self.by_session.get_mut(session) {
            view.heard(pull, looked, now);
        }
        let Some(view) = self.by_session.get(session) else {
            return;
        };
        let Some(content) = view.content.as_deref() else {
            return;
        };
        let is_fresh = !view.is_old;
        let is_settled = |write: &mut Write| {
            let is_rerun = matches!(write.deed, Deed::Rerun { .. });
            let is_told = write.stage == Stage::Done && is_fresh && !is_rerun;
            !write.is_busy() && (is_told || write.is_settled(content))
        };
        let settled = self.writes.get_mut(session).is_some_and(is_settled);
        if settled {
            self.writes.remove(session);
        }
    }

    /// Nobody else changes the same pull request at the same time.
    pub(crate) fn begin_write(&mut self, session: &str, write: Write) -> bool {
        let is_busy =
            self.is_busy(&write.pull) || self.writes.get(session).is_some_and(Write::is_busy);
        if !is_busy {
            self.writes.insert(session.to_owned(), write);
        }
        !is_busy
    }

    pub(crate) fn is_busy(&self, pull: &PullRef) -> bool {
        let mut all = self.writes.values();
        all.any(|write| write.is_busy() && write.pull.is_same(pull))
    }

    /// Without a `stage` there is nothing to say about it.
    pub(crate) fn end_write(&mut self, session: &str, stage: Option<Stage>) {
        match (stage, self.writes.get_mut(session)) {
            (Some(stage), Some(write)) => write.stage = stage,
            _ => {
                self.writes.remove(session);
            }
        }
    }

    pub(crate) fn write(&self, session: &str, pull: &PullRef) -> Option<&Write> {
        let write = self.writes.get(session);
        write.filter(|write| write.pull.is_same(pull))
    }

    /// The user's words are on their way to this pull request.
    pub(crate) fn is_posting(&self, pull: &PullRef) -> bool {
        let mut all = self.writes.values();
        all.any(|write| {
            write.stage == Stage::Writing
                && matches!(write.deed, Deed::Post(_))
                && write.pull.is_same(pull)
        })
    }

    /// The user has checks of this pull request run again, and GitHub has not answered.
    pub(crate) fn is_rerunning(&self, pull: &PullRef) -> bool {
        let mut all = self.writes.values();
        all.any(|write| {
            write.is_busy() && matches!(write.deed, Deed::Rerun { .. }) && write.pull.is_same(pull)
        })
    }

    pub(crate) fn began_again(&mut self, pages: Vec<String>) {
        self.reran.extend(pages);
    }

    pub(crate) fn reran(&self) -> &HashSet<String> {
        &self.reran
    }

    /// What the user had run again has not failed for the watch, but runs.
    pub(crate) fn without_reran(&self, seen: &mut Seen) {
        let before = seen.failed.len();
        seen.failed.retain(|check| !self.reran.contains(&check.url));
        seen.checks_run |= seen.failed.len() < before;
    }

    /// It is not known what GitHub would have made of it if the app ended now.
    pub(crate) fn is_writing(&self) -> bool {
        let mut all = self.writes.values();
        all.any(|write| write.stage == Stage::Writing)
    }

    pub(crate) fn look_anew(&mut self, session: &str, now: Instant) {
        if let Some(view) = self.by_session.get_mut(session) {
            view.look_anew(now);
        }
    }

    pub(crate) fn hurry(&mut self, session: &str, now: Instant) {
        if let Some(view) = self.by_session.get_mut(session) {
            view.hurry(now);
        }
    }

    pub(crate) fn forget(&mut self, session: &str) {
        self.by_session.remove(session);
    }

    /// The user looked at all that there is, and looks at something else now.
    pub(crate) fn saw(&mut self, session: &str) {
        if let Some(view) = self.by_session.get_mut(session)
            && let Some(content) = &view.content
        {
            view.seen = Some(content.summary.commit.clone());
        }
        self.writes
            .retain(|owner, write| owner != session || write.is_busy());
    }

    /// Opens the log of the check with this address in place of any other, or closes it. Returns
    /// what to read, which is told with `heard_log`.
    pub(crate) fn toggle_log(&mut self, session: &str, page: &str) -> Option<(PullRef, String)> {
        let view = self.by_session.get_mut(session)?;
        if view.log.take_if(|(open, _)| open == page).is_some() {
            return None;
        }
        let checks = &view.content.as_ref()?.summary.checks.items;
        let check = checks.iter().find(|check| check.url == page)?;
        let job = log::job_of(check, &view.pull)?.to_owned();
        view.log = Some((page.to_owned(), Log::Reading));
        Some((view.pull.clone(), job))
    }

    /// Ignores a log that was closed meanwhile.
    pub(crate) fn heard_log(&mut self, session: &str, page: &str, read: Result<Excerpt, Trouble>) {
        let log = self
            .by_session
            .get_mut(session)
            .and_then(|it| it.log.as_mut());
        if let Some((_, log)) = log.filter(|(open, _)| open == page) {
            *log = match read {
                Ok(excerpt) => Log::Read(Rc::new(excerpt)),
                Err(trouble) => Log::Failed(trouble),
            };
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;

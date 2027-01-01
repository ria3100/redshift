// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user says on GitHub about a pull request, and resolving its threads. GitHub is asked
//! again before anything is written, and after it if it is not clear what came of it.

use redshift_core::pull::{PullRef, ReplyTo};
use serde_json::{Value, json};

use super::merge::{Stage, is_own_error};
use super::{Ask, Comment, Content, Listed, Thread, Words, look};
use crate::github::{Output, Trouble};
use crate::watch::text;

/// Runs `gh` with these arguments and this input.
pub(crate) type Send<'a> = &'a mut dyn FnMut(&[&str], &str) -> Result<Output, Trouble>;

/// Why the user cannot say something there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Obstacle {
    /// The pull request was merged or closed.
    Ended,
    /// The thread is not there any more.
    Gone,
    /// Only people who can write to the repository can comment.
    Locked,
    NoPermission,
}

pub(crate) fn thread<'a>(content: &'a Content, id: &str) -> Option<&'a Thread> {
    content.threads.items.iter().find(|thread| thread.id == id)
}

pub(crate) fn cannot_post(content: &Content, to: &ReplyTo) -> Option<Obstacle> {
    let merging = &content.summary.merging;
    if merging.ended.is_some() {
        return Some(Obstacle::Ended);
    }
    let is_locked = content.is_locked && merging.rights.can_write != Some(true);
    let lacks = match to {
        ReplyTo::Pull => is_locked,
        ReplyTo::Thread(id) => match thread(content, id) {
            Some(thread) => !thread.allows.reply,
            None => return Some(Obstacle::Gone),
        },
    };
    lacks.then_some(if is_locked {
        Obstacle::Locked
    } else {
        Obstacle::NoPermission
    })
}

/// Why the user cannot make the thread `resolved`, or open again.
pub(crate) fn cannot_settle(content: &Content, id: &str, resolved: bool) -> Option<Obstacle> {
    if content.summary.merging.ended.is_some() {
        return Some(Obstacle::Ended);
    }
    let Some(thread) = thread(content, id) else {
        return Some(Obstacle::Gone);
    };
    let can = if resolved {
        thread.allows.resolve
    } else {
        thread.allows.unresolve
    };
    (!can && thread.is_resolved != resolved).then_some(Obstacle::NoPermission)
}

/// What the user says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Letter {
    pub(crate) to: ReplyTo,
    /// It is sent as it is.
    pub(crate) text: String,
    /// The comments that were there when the user said it first. The same text in another one of
    /// theirs is this.
    known: Vec<String>,
}

impl Letter {
    pub(crate) fn new(content: &Content, to: ReplyTo, text: String) -> Self {
        let known = comments(content, &to);
        Self {
            known: known.map(|comment| comment.id.clone()).collect(),
            to,
            text,
        }
    }

    /// The user says the same again, as it is not known what came of it.
    pub(crate) fn is_again(&self, before: &Self) -> bool {
        self.to == before.to && self.text == before.text
    }

    pub(crate) fn is_in(&self, content: &Content) -> bool {
        let shown = Words::of_comment(&self.text);
        comments(content, &self.to).any(|comment| {
            comment.is_own && comment.words == shown && !self.known.contains(&comment.id)
        })
    }
}

fn comments<'a>(content: &'a Content, to: &ReplyTo) -> impl Iterator<Item = &'a Comment> {
    let list: Option<&Listed<Comment>> = match to {
        ReplyTo::Pull => Some(&content.comments),
        ReplyTo::Thread(id) => thread(content, id).map(|thread| &thread.comments),
    };
    list.into_iter().flat_map(|list| &list.items)
}

/// Returns what there is to say about it, which is nothing if it is on GitHub.
pub(crate) fn post(
    read: Ask<'_>,
    send: Send<'_>,
    pull: &PullRef,
    letter: &Letter,
) -> Option<Stage> {
    let content = match look(read, pull).result {
        Ok(content) => content,
        Err(trouble) => return Some(Stage::Failed(trouble)),
    };
    if letter.is_in(&content) {
        return None;
    }
    if let Some(obstacle) = cannot_post(&content, &letter.to) {
        return Some(Stage::Refused(obstacle));
    }
    let (query, subject) = match &letter.to {
        ReplyTo::Thread(id) => (
            "mutation($subject: ID!, $text: String!) { done: addPullRequestReviewThreadReply(
               input: {pullRequestReviewThreadId: $subject, body: $text}
             ) { comment { state } } }",
            id,
        ),
        ReplyTo::Pull => (
            "mutation($subject: ID!, $text: String!) { done: addComment(
               input: {subjectId: $subject, body: $text}
             ) { subject { id } } }",
            &content.id,
        ),
    };
    let variables = json!({"subject": subject, "text": letter.text});
    match write(send, pull, query, &variables) {
        // GitHub adds it to a review that the user has begun there and not sent.
        Ok(done) if done["comment"]["state"] == "PENDING" => Some(Stage::InReview),
        Ok(_) => None,
        Err(Failure::Refused(stage)) => Some(stage),
        Err(Failure::Unclear) => {
            let now = look(read, pull).result;
            let is_there = now.is_ok_and(|content| letter.is_in(&content));
            (!is_there).then_some(Stage::Unclear)
        }
    }
}

/// Resolves a thread or takes that back. Returns as [`post`] does.
pub(crate) fn settle(
    read: Ask<'_>,
    send: Send<'_>,
    pull: &PullRef,
    id: &str,
    resolved: bool,
) -> Option<Stage> {
    let content = match look(read, pull).result {
        Ok(content) => content,
        Err(trouble) => return Some(Stage::Failed(trouble)),
    };
    if let Some(obstacle) = cannot_settle(&content, id, resolved) {
        return Some(Stage::Refused(obstacle));
    }
    if is_settled(&content, id, resolved) {
        return None;
    }
    let name = if resolved {
        "resolveReviewThread"
    } else {
        "unresolveReviewThread"
    };
    let query = format!(
        "mutation($subject: ID!) {{ done: {name}(input: {{threadId: $subject}}) {{
           thread {{ id }}
         }} }}"
    );
    match write(send, pull, &query, &json!({"subject": id})) {
        Ok(_) => None,
        Err(Failure::Refused(stage)) => Some(stage),
        Err(Failure::Unclear) => {
            let now = look(read, pull).result;
            let is_done = now.is_ok_and(|content| is_settled(&content, id, resolved));
            (!is_done).then_some(Stage::Unclear)
        }
    }
}

pub(crate) fn is_settled(content: &Content, id: &str, resolved: bool) -> bool {
    thread(content, id).is_some_and(|thread| thread.is_resolved == resolved)
}

enum Failure {
    /// Nothing was written.
    Refused(Stage),
    /// It may have been.
    Unclear,
}

/// The texts go through the input of `gh`, as others on this Mac can read its arguments.
fn write(send: Send<'_>, pull: &PullRef, query: &str, variables: &Value) -> Result<Value, Failure> {
    let input = json!({"query": query, "variables": variables}).to_string();
    let args = ["api", "graphql", "--hostname", &pull.host, "--input", "-"];
    let refused = |trouble: Trouble| {
        Failure::Refused(if trouble.is_gone() {
            Stage::Refused(Obstacle::Gone)
        } else {
            Stage::Failed(trouble)
        })
    };
    let output = match send(&args, &input) {
        Ok(output) => output,
        // It may have been ended while GitHub was at it.
        Err(Trouble::NoAnswer(_)) => return Err(Failure::Unclear),
        Err(trouble) => return Err(refused(trouble)),
    };
    let told = output.json().unwrap_or_default();
    if told["data"]["done"].is_object() {
        return Ok(told["data"]["done"].clone());
    }
    let mut errors = told["errors"].as_array().into_iter().flatten();
    let said = errors.next().map(|error| text(&error["message"]));
    match (output.answer(), said) {
        (Err(trouble @ (Trouble::SignedOut | Trouble::Missing)), _) => Err(refused(trouble)),
        (_, Some(said)) if !is_own_error(said) => Err(refused(Trouble::NoAnswer(said.to_owned()))),
        (Err(trouble), None) if is_refused(&trouble) => Err(refused(trouble)),
        _ => Err(Failure::Unclear),
    }
}

/// GitHub answered that it does not take it, without a word in the form of GraphQL.
fn is_refused(trouble: &Trouble) -> bool {
    let Trouble::NoAnswer(said) = trouble else {
        return true;
    };
    said.contains("(HTTP 4") && !said.contains("(HTTP 408)")
}

#[cfg(test)]
mod tests;

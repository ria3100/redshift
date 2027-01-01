// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the panel with a pull request shows.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::rc::Rc;

use redshift_core::pull::{Hurdle, Method, PullRef, ReplyTo, Standing};
use redshift_core::watch::Ended;
use redshift_protocol::contract::{
    CheckRerun, ChecksState, FoldReason, MergeHurdle, MergeMethod, MergeNote, MergeStanding,
    OtherPull, PostObstacle, PostState, PostTo, PullCheck, PullComment, PullCommit, PullLog,
    PullMerging, PullNews, PullOpinion, PullPage, PullPosting, PullRerunning, PullSnapshot,
    PullState, PullTalk, PullThread, PullWords, PullWork, RerunObstacle, RerunState, StateMeaning,
    Step, StepItem,
};

use super::{checks_state, pull_meaning, trouble_item};
use crate::checks::Check;
use crate::github::Trouble;
use crate::pull::log::{Log, job_of};
use crate::pull::merge::{Deed, Stage, Write};
use crate::pull::reply::{Obstacle, cannot_post, cannot_settle};
use crate::pull::rerun::{self, Again};
use crate::pull::{Comment, Content, News, Opinion, Summary, Thread, Words, seconds_of};

/// All that the panel depends on. It is cheap to compare, as what is the same is the same `Rc`.
#[derive(Clone, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each can be so without the others"
)]
pub(crate) struct PullShown {
    pub(crate) session: Option<String>,
    pub(crate) pull: Option<PullRef>,
    pub(crate) loading: bool,
    pub(crate) rests: bool,
    pub(crate) content: Option<Rc<Content>>,
    /// Something was written to GitHub since the content was read.
    pub(crate) is_old: bool,
    pub(crate) trouble: Option<Trouble>,
    /// What can be done about the branch.
    pub(crate) solves: Vec<StepItem>,
    pub(crate) news: Option<News>,
    pub(crate) log: Option<(String, Log)>,
    pub(crate) is_watched: bool,
    pub(crate) writing: Writing,
}

/// What the user has GitHub change.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Writing {
    pub(crate) own: Option<Write>,
    /// Also if it is done from another session.
    pub(crate) is_busy: bool,
    /// Addresses of checks that run again.
    pub(crate) reran: HashSet<String>,
}

impl PullShown {
    pub(crate) fn snapshot(&self) -> PullSnapshot {
        PullSnapshot {
            session: self.session.clone(),
            number: self.pull.as_ref().map(|pull| pull.number),
            loading: self.loading,
            rests: self.rests,
            page: (self.content.as_deref()).map(|content| self.page(content)),
            trouble: self.trouble.as_ref().map(trouble_item),
        }
    }

    fn page(&self, content: &Content) -> PullPage {
        let summary = &content.summary;
        let (standing, meaning, hurdles) = standing(if self.is_old {
            Standing::Checking
        } else {
            summary.merging.standing()
        });
        let mut talks: Vec<(&str, PullTalk)> = (content.threads.items.iter())
            .map(|it| thread(content, it))
            .chain(content.comments.items.iter().map(remark))
            .collect();
        talks.sort_by_key(|(last, _)| Reverse(*last));
        PullPage {
            key: self.pull.as_ref().map_or_default(PullRef::url),
            number: summary.number,
            title: summary.title.clone(),
            state: match standing {
                MergeStanding::Merged => PullState::Merged,
                MergeStanding::Closed => PullState::Closed,
                MergeStanding::Draft => PullState::Draft,
                _ => PullState::Open,
            },
            author: summary.author.clone(),
            head: summary.head.clone(),
            base: summary.base.clone(),
            resolve: match standing {
                MergeStanding::Conflicts => self.solve(Step::ResolveConflicts),
                MergeStanding::Behind => self.solve(Step::UpdateBranch),
                _ => None,
            },
            merging: merging(summary).filter(|_| !self.is_old),
            can_end_draft: !self.is_old && summary.merging.can_end_draft(),
            work: self.writing.own.as_ref().and_then(work),
            posting: self.writing.own.as_ref().and_then(posting),
            rerunning: self.writing.own.as_ref().and_then(rerunning),
            is_busy: self.writing.is_busy || self.is_old,
            cannot_comment: cannot_post(content, &ReplyTo::Pull).map(obstacle),
            notes: match standing {
                MergeStanding::Merged | MergeStanding::Closed => Vec::new(),
                _ => notes(summary),
            },
            standing,
            meaning,
            hurdles,
            opinions: (summary.opinions.items.iter())
                .map(|(reviewer, opinion)| PullOpinion {
                    reviewer: reviewer.clone(),
                    approved: *opinion == Opinion::Approved,
                })
                .collect(),
            more_opinions: summary.opinions.is_cut,
            news: self.news.map(|news| match news {
                News::Commits(count) => PullNews::Commits {
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                },
                News::Unclear => PullNews::Unclear,
            }),
            others: (content.others.iter())
                .map(|other| OtherPull {
                    number: other.number,
                    title: other.title.clone(),
                    base: other.base.clone(),
                    repository: other.repository.clone(),
                })
                .collect(),
            can_choose: !self.is_watched,
            description: words(&content.description),
            checks: (summary.checks.items.iter())
                .map(|one| self.check(content, one))
                .collect(),
            more_checks: summary.checks.is_cut,
            unread_failures: u32::try_from(summary.unread_failures).unwrap_or(u32::MAX),
            commits: (content.commits.items.iter())
                .map(|commit| PullCommit {
                    id: commit.id.clone(),
                    title: commit.title.clone(),
                    author: commit.author.clone(),
                    written: seconds_of(&commit.written),
                })
                .collect(),
            more_commits: content.commits.is_cut,
            more_talks: content.threads.is_cut || content.comments.is_cut,
            talks: talks.into_iter().map(|(_, talk)| talk).collect(),
        }
    }

    fn solve(&self, step: Step) -> Option<StepItem> {
        let mut all = self.solves.iter();
        all.find(|item| item.step == step).cloned()
    }

    fn check(&self, content: &Content, check: &Check) -> PullCheck {
        let state = checks_state(Some(check.outcome));
        let again = (self.pull.as_ref())
            .and_then(|pull| Again::of(content, pull, &check.url, &self.writing.reran));
        let log = self.log.as_ref().filter(|(page, _)| *page == check.url);
        PullCheck {
            name: check.name.clone(),
            meaning: match state {
                ChecksState::Pending => StateMeaning::Working,
                _ => pull_meaning(&PullState::Open, &state, false),
            },
            state,
            required: check.required,
            page: Some(check.url.clone()).filter(|page| !page.is_empty()),
            has_log: (self.pull.as_ref()).is_some_and(|pull| job_of(check, pull).is_some()),
            rerun: again.map(|again| CheckRerun {
                checks: u32::try_from(again.pages.len()).unwrap_or(u32::MAX),
                obstacle: again.obstacle.map(rerun_obstacle),
            }),
            log: log.map(|(_, log)| match log {
                Log::Reading => PullLog::Reading,
                Log::Read(excerpt) => PullLog::Read {
                    text: excerpt.text.clone(),
                    cut: excerpt.is_cut,
                },
                Log::Failed(trouble) => PullLog::Failed {
                    trouble: trouble_item(trouble),
                },
            }),
        }
    }
}

fn standing(standing: Standing) -> (MergeStanding, StateMeaning, Vec<MergeHurdle>) {
    let (standing, meaning) = match standing {
        Standing::Blocked(hurdles) => {
            let hurdles = hurdles.into_iter().map(hurdle).collect();
            return (MergeStanding::Blocked, StateMeaning::Waits, hurdles);
        }
        Standing::Ended(Ended::Merged) => (MergeStanding::Merged, StateMeaning::Other),
        Standing::Ended(Ended::Closed) => (MergeStanding::Closed, StateMeaning::Other),
        Standing::Draft => (MergeStanding::Draft, StateMeaning::Other),
        Standing::Ready => (MergeStanding::Ready, StateMeaning::Done),
        Standing::Behind => (MergeStanding::Behind, StateMeaning::Waits),
        Standing::Conflicts => (MergeStanding::Conflicts, StateMeaning::Failed),
        Standing::Checking => (MergeStanding::Checking, StateMeaning::Other),
        Standing::Unclear => (MergeStanding::Unclear, StateMeaning::Other),
    };
    (standing, meaning, Vec::new())
}

fn merging(summary: &Summary) -> Option<PullMerging> {
    let item = |method: Method| match method {
        Method::Merge => MergeMethod::Merge,
        Method::Squash => MergeMethod::Squash,
        Method::Rebase => MergeMethod::Rebase,
    };
    let preferred = summary.methods.preferred?;
    summary.merging.can_merge().then(|| PullMerging {
        methods: summary.methods.allowed.iter().copied().map(item).collect(),
        preferred: item(preferred),
    })
}

/// `None` for what [`posting`] and [`rerunning`] tell.
fn work(write: &Write) -> Option<PullWork> {
    Some(match (&write.stage, &write.deed) {
        (_, Deed::Post(_) | Deed::Settle { .. } | Deed::Rerun { .. })
        | (Stage::Refused(_) | Stage::NotRun(_) | Stage::InReview, _) => return None,
        (Stage::Looking, _) => PullWork::Looking,
        (Stage::Writing, Deed::Merge) => PullWork::Merging,
        (Stage::Writing, Deed::EndDraft) => PullWork::EndingDraft,
        (Stage::Changed, _) => PullWork::Changed,
        (Stage::Unclear, _) => PullWork::Unclear,
        (Stage::Done, Deed::Merge) => PullWork::Merged,
        (Stage::Done, Deed::EndDraft) => PullWork::DraftEnded,
        (Stage::Failed(trouble), Deed::Merge) => PullWork::NotMerged {
            trouble: trouble_item(trouble),
        },
        (Stage::Failed(trouble), Deed::EndDraft) => PullWork::StillDraft {
            trouble: trouble_item(trouble),
        },
    })
}

pub(crate) fn post_to(to: &ReplyTo) -> PostTo {
    match to {
        ReplyTo::Pull => PostTo::Pull,
        ReplyTo::Thread(id) => PostTo::Talk { id: id.clone() },
    }
}

fn posting(write: &Write) -> Option<PullPosting> {
    let to = match &write.deed {
        Deed::Merge | Deed::EndDraft | Deed::Rerun { .. } => return None,
        Deed::Post(letter) => post_to(&letter.to),
        Deed::Settle { thread, .. } => PostTo::Talk { id: thread.clone() },
    };
    let state = match (&write.stage, &write.deed) {
        (Stage::Refused(why), _) => PostState::Refused {
            why: obstacle(*why),
        },
        (Stage::InReview, _) => PostState::InReview,
        (Stage::Unclear, _) => PostState::Unclear,
        (Stage::Failed(trouble), Deed::Settle { .. }) => PostState::NotSettled {
            trouble: trouble_item(trouble),
        },
        (Stage::Failed(trouble), _) => PostState::NotPosted {
            trouble: trouble_item(trouble),
        },
        (_, Deed::Settle { resolved, .. }) if *resolved => PostState::Resolving,
        (_, Deed::Settle { .. }) => PostState::Reopening,
        _ => PostState::Posting,
    };
    Some(PullPosting { to, state })
}

fn rerunning(write: &Write) -> Option<PullRerunning> {
    let Deed::Rerun { page } = &write.deed else {
        return None;
    };
    let state = match &write.stage {
        Stage::Looking | Stage::Writing => RerunState::Starting,
        Stage::Done => RerunState::Started,
        Stage::NotRun(why) => RerunState::Refused {
            why: rerun_obstacle(*why),
        },
        Stage::Changed | Stage::Refused(_) | Stage::InReview => RerunState::Changed,
        Stage::Unclear => RerunState::Unclear,
        Stage::Failed(trouble) => RerunState::Failed {
            trouble: trouble_item(trouble),
        },
    };
    Some(PullRerunning {
        page: page.clone(),
        state,
    })
}

fn rerun_obstacle(obstacle: rerun::Obstacle) -> RerunObstacle {
    match obstacle {
        rerun::Obstacle::Running => RerunObstacle::Running,
        rerun::Obstacle::TooOld => RerunObstacle::TooOld,
        rerun::Obstacle::NoPermission => RerunObstacle::NoPermission,
    }
}

fn obstacle(obstacle: Obstacle) -> PostObstacle {
    match obstacle {
        Obstacle::Ended => PostObstacle::Ended,
        Obstacle::Gone => PostObstacle::Gone,
        Obstacle::Locked => PostObstacle::Locked,
        Obstacle::NoPermission => PostObstacle::NoPermission,
    }
}

fn hurdle(hurdle: Hurdle) -> MergeHurdle {
    let all = |names: Vec<String>| names.join(", ");
    match hurdle {
        Hurdle::Failed(names) => MergeHurdle::Failed { names: all(names) },
        Hurdle::Held(names) => MergeHurdle::Held { names: all(names) },
        Hurdle::Running(names) => MergeHurdle::Running { names: all(names) },
        Hurdle::Missing(names) => MergeHurdle::Missing { names: all(names) },
        Hurdle::ChangesRequested(names) => MergeHurdle::ChangesRequested { names: all(names) },
        Hurdle::LacksApproval => MergeHurdle::LacksApproval,
        Hurdle::Unresolved(count) => MergeHurdle::Unresolved { count },
    }
}

fn notes(summary: &Summary) -> Vec<MergeNote> {
    let notes = [
        (
            summary.merging.rights.can_write == Some(false),
            MergeNote::NoPermission,
        ),
        (summary.merging.has_queue, MergeNote::Queue),
        (summary.merges_itself, MergeNote::MergesItself),
    ];
    let notes = notes.into_iter().filter(|(applies, _)| *applies);
    notes.map(|(_, note)| note).collect()
}

/// With the time of what was said there last.
fn thread<'a>(content: &Content, thread: &'a Thread) -> (&'a str, PullTalk) {
    let comments = &thread.comments.items;
    let last = comments.iter().map(|comment| comment.written.as_str());
    let talk = PullTalk {
        id: thread.id.clone(),
        place: Some(thread.place()),
        folded: if thread.is_resolved {
            Some(FoldReason::Resolved)
        } else if thread.is_outdated {
            Some(FoldReason::Outdated)
        } else {
            (comments.iter().all(|comment| comment.is_folded)).then_some(FoldReason::Hidden)
        },
        comments: comments.iter().map(comment).collect(),
        more: thread.comments.is_cut,
        can_quote: comments.iter().any(Comment::can_quote),
        thread: Some(PullThread {
            cannot_reply: cannot_post(content, &ReplyTo::Thread(thread.id.clone())).map(obstacle),
            resolved: thread.is_resolved,
            cannot_settle: cannot_settle(content, &thread.id, !thread.is_resolved).map(obstacle),
        }),
    };
    (last.max().unwrap_or_default(), talk)
}

fn remark(remark: &Comment) -> (&str, PullTalk) {
    let talk = PullTalk {
        id: remark.id.clone(),
        place: None,
        folded: remark.is_folded.then_some(FoldReason::Hidden),
        comments: vec![comment(remark)],
        more: false,
        can_quote: remark.can_quote(),
        thread: None,
    };
    (&remark.written, talk)
}

fn comment(comment: &Comment) -> PullComment {
    PullComment {
        id: comment.id.clone(),
        author: comment.author.clone(),
        written: seconds_of(&comment.written),
        edited: comment.is_edited,
        words: words(&comment.words),
        has_page: comment.url.is_some(),
    }
}

fn words(words: &Words) -> PullWords {
    PullWords {
        text: words.text.clone(),
        cut: words.is_cut,
        had_hidden: words.had_hidden,
    }
}

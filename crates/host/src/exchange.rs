// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What one agent and the user have between them: the conversation, what the agent waits for, and
//! its process. What it means for the session is the controller's to know.

use std::collections::{HashMap, HashSet};
use std::thread::JoinHandle;

use redshift_agent::{Answer, Approval, Context, Event, Inquiry, Onward, Reply, Retry};
use redshift_core::attention::Alert;
use redshift_core::detail::Detail;
use redshift_core::text::visible;
use redshift_core::timeline::{Item, Notice, Timeline, Tool, ToolStatus};

use crate::agent::Running;

#[derive(Default)]
pub(crate) struct Exchange {
    pub(crate) timeline: Timeline,
    pub(crate) approvals: Vec<Approval>,
    pub(crate) inquiries: Vec<Inquiry>,
    /// The agent waits to ask its model again.
    pub(crate) retry: Option<Retry>,
    pub(crate) agent: Option<Running>,
    /// Ends the agent before this one.
    pub(crate) ending: Option<JoinHandle<()>>,
    /// How full the agent's memory of it is, as last told.
    pub(crate) context: Option<Context>,
    pub(crate) is_save_due: bool,
}

/// What the user opened in a conversation to look closer.
#[derive(Default)]
pub(crate) struct Opened {
    /// Rows of tool calls.
    pub(crate) rows: HashSet<usize>,
    /// Tool calls that show all that was kept.
    pub(crate) full: HashSet<String>,
    /// What came of the tool calls in open rows.
    pub(crate) details: HashMap<String, Detail>,
    /// What a bot was given with its request.
    pub(crate) given: bool,
}

impl Opened {
    pub(crate) fn open(&mut self, row: usize) {
        self.rows.insert(row);
    }

    /// `tools` are those in the row.
    pub(crate) fn close(&mut self, row: usize, tools: &HashSet<String>) {
        self.rows.remove(&row);
        for tool in tools {
            self.full.remove(tool);
            self.details.remove(tool);
        }
    }

    /// Unless the row was closed again.
    pub(crate) fn show(&mut self, row: usize, details: HashMap<String, Detail>) {
        if self.rows.contains(&row) {
            self.details.extend(details);
        }
    }

    /// If its row is open.
    pub(crate) fn add(&mut self, done: &Done) {
        if self.rows.contains(&done.row) {
            self.details.insert(done.tool.clone(), done.detail.clone());
        }
    }
}

/// What came of a tool call.
pub(crate) struct Done {
    /// The row that the call is in.
    pub(crate) row: usize,
    pub(crate) tool: String,
    pub(crate) detail: Detail,
}

/// What an event changed that others may have to know.
pub(crate) enum Taken {
    /// Nothing but the conversation.
    Quietly,
    /// A tool is done; what came of it is to be kept.
    Tool(Option<Done>),
    /// The agent waits for the user. `None` if it did already.
    Waits(Option<Alert>),
    /// It is not about the conversation.
    Not(Event),
}

impl Exchange {
    pub(crate) fn of(items: Vec<Item>) -> Self {
        Self {
            timeline: Timeline::restore(items),
            ..Self::default()
        }
    }

    /// The agent waits for the user.
    pub(crate) fn needs_user(&self) -> bool {
        !self.approvals.is_empty() || !self.inquiries.is_empty()
    }

    /// What the agent goes on with by itself.
    pub(crate) fn onward(&self) -> Onward {
        self.agent.as_ref().map_or_default(Running::onward)
    }

    /// Lets the agent end, if there is one. The next one begins once it is gone.
    pub(crate) fn end_agent(&mut self) {
        if let Some(agent) = self.agent.take() {
            self.ending = agent.end();
        }
    }

    /// The same, but all that it runs is told at once.
    pub(crate) fn force_end_agent(&mut self) {
        if let Some(agent) = self.agent.take() {
            self.ending = agent.force_end();
        }
    }

    /// What the next agent, or who changes its files, waits for.
    pub(crate) fn take_ending(&mut self) -> Option<JoinHandle<()>> {
        self.ending.take()
    }

    /// Something that the agent left in the background still runs.
    pub(crate) fn leaves_work(&self) -> bool {
        self.agent.as_ref().is_some_and(Running::leaves_work)
    }

    /// Nothing waits for the user or the model any more.
    pub(crate) fn settle(&mut self) {
        self.approvals.clear();
        self.inquiries.clear();
        self.retry = None;
    }

    pub(crate) fn take(&mut self, event: Event) -> Taken {
        match event {
            Event::Text(text) => self.timeline.text(&text),
            Event::TextEnd => self.timeline.end_text(),
            Event::Retries(retry) => self.retry = retry,
            Event::Context(context) => self.context = Some(context),
            Event::Compacted => {
                self.context = None;
                self.timeline.push(Item::Notice(Notice::Compacted));
            }
            Event::NoWorkers(why) => {
                let notice = Item::Notice(Notice::NoWorkers { why });
                // It is found out again each time the agent starts.
                if !self.timeline.items().contains(&notice) {
                    self.timeline.push(notice);
                }
            }
            Event::ToolStarted {
                id,
                name,
                kind,
                detail,
            } => self.timeline.push(Item::Tool(Tool {
                id,
                kind,
                name,
                detail,
                status: ToolStatus::Running,
            })),
            Event::ToolFinished { id, failed, detail } => {
                self.timeline.finish_tool(&id, failed);
                let row = self.timeline.row_of(&id);
                let done = row.zip(detail).map(|(row, detail)| Done {
                    row,
                    tool: id,
                    detail,
                });
                return Taken::Tool(done);
            }
            Event::ApprovalRequested(approval) => {
                let waited = self.needs_user();
                self.approvals.push(approval);
                return Taken::Waits((!waited).then_some(Alert::Approval));
            }
            Event::Asked(inquiry) => {
                let waited = self.needs_user();
                self.inquiries.push(inquiry);
                return Taken::Waits((!waited).then_some(Alert::Question));
            }
            Event::Withdrawn { ref id } => {
                self.approvals.retain(|other| other.id != *id);
                self.inquiries.retain(|other| other.id != *id);
                return Taken::Not(event);
            }
            event => return Taken::Not(event),
        }
        Taken::Quietly
    }

    /// Says something to the agent, if one runs, and returns what came of it.
    pub(crate) fn tell(&mut self, say: impl FnOnce(&mut Running) -> Vec<Event>) -> Vec<Event> {
        self.agent.as_mut().map_or_default(say)
    }

    pub(crate) fn answer(&mut self, approval: &str, answer: &Answer) -> Vec<Event> {
        self.approvals.retain(|other| other.id != approval);
        self.tell(|agent| agent.answer(approval, answer))
    }

    /// Without `answers`, closes the questions. With them, the words say the same for the
    /// conversation.
    pub(crate) fn answer_questions(
        &mut self,
        inquiry: &str,
        answers: Option<(&[Reply], &[String])>,
    ) -> Vec<Event> {
        let Some(index) = self.inquiries.iter().position(|other| other.id == inquiry) else {
            return Vec::new();
        };
        let asked = self.inquiries.remove(index);
        if let Some((_, words)) = answers {
            let text = asked
                .questions
                .iter()
                .zip(words)
                .map(|(question, answer)| format!("{}\n{answer}", visible(&question.text)))
                .collect::<Vec<_>>()
                .join("\n\n");
            self.timeline.push(Item::user(text));
        }
        self.tell(|agent| agent.answer_questions(inquiry, answers.map(|(replies, _)| replies)))
    }

    pub(crate) fn tools_in(&self, row: usize) -> HashSet<String> {
        let tools = self.timeline.tools_in(row);
        tools.map(|tool| tool.id.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::detail::Excerpt;
    use redshift_core::timeline::{NoWorkers, ToolKind};

    use super::*;

    fn started(id: &str) -> Event {
        Event::ToolStarted {
            id: id.into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            detail: "ls".into(),
        }
    }

    fn finished(id: &str) -> Event {
        Event::ToolFinished {
            id: id.into(),
            failed: false,
            detail: Some(Detail::Text(Excerpt::of("a"))),
        }
    }

    #[test]
    fn what_a_tool_did_is_shown_only_in_an_open_row() {
        let (mut exchange, mut opened) = (Exchange::default(), Opened::default());
        let done = |exchange: &mut Exchange, tool: &str| {
            exchange.take(started(tool));
            match exchange.take(finished(tool)) {
                Taken::Tool(Some(done)) => done,
                _ => panic!("a tool is done"),
            }
        };
        let first = done(&mut exchange, "a");
        assert_eq!(first.tool, "a");
        opened.add(&first);
        assert!(opened.details.is_empty());
        opened.open(first.row);
        assert_eq!(
            exchange.tools_in(first.row),
            HashSet::from(["a".to_owned()])
        );
        opened.add(&done(&mut exchange, "b"));
        assert!(opened.details.contains_key("b"));
        opened.close(first.row, &exchange.tools_in(first.row));
        opened.show(first.row, HashMap::from([("a".into(), first.detail)]));
        assert!(opened.details.is_empty(), "it was closed meanwhile");
        let unknown = exchange.take(finished("c"));
        assert!(matches!(unknown, Taken::Tool(None)));
    }

    #[test]
    fn that_there_are_no_workers_is_said_once() {
        let mut exchange = Exchange::default();
        let old = || NoWorkers::TooOld { needed: "2".into() };
        for why in [old(), old(), NoWorkers::NoHook] {
            exchange.take(Event::NoWorkers(why));
        }
        let notices = [old(), NoWorkers::NoHook];
        let notices = notices.map(|why| Item::Notice(Notice::NoWorkers { why }));
        assert_eq!(exchange.timeline.items(), notices);
    }
}

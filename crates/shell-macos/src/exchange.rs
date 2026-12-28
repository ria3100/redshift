// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What one agent and the user have between them: the conversation, what the agent waits for, and
//! its process. What it means for the session is the controller's to know.

use std::collections::{HashMap, HashSet};

use redshift_agent::{Answer, Approval, Event, Inquiry, Onward, Reply};
use redshift_core::attention::Alert;
use redshift_core::detail::Detail;
use redshift_core::text::visible;
use redshift_core::timeline::{Item, Timeline, Tool, ToolStatus};

use crate::agent::Running;

#[derive(Default)]
pub(crate) struct Exchange {
    pub(crate) timeline: Timeline,
    pub(crate) approvals: Vec<Approval>,
    pub(crate) inquiries: Vec<Inquiry>,
    pub(crate) agent: Option<Running>,
    pub(crate) opened: Opened,
    pub(crate) is_save_due: bool,
}

/// What the user opened to look closer.
#[derive(Default)]
pub(crate) struct Opened {
    /// Rows of tool calls.
    pub(crate) rows: HashSet<usize>,
    /// Tool calls that show all that was kept.
    pub(crate) full: HashSet<String>,
    /// What came of the tool calls in open rows.
    pub(crate) details: HashMap<String, Detail>,
}

/// What an event changed that others may have to know.
pub(crate) enum Taken {
    /// Nothing but the conversation.
    Quietly,
    /// A tool is done; what came of it is to be kept under its ID.
    Tool(Option<(String, Detail)>),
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

    /// Nothing waits for the user any more.
    pub(crate) fn settle(&mut self) {
        self.approvals.clear();
        self.inquiries.clear();
    }

    pub(crate) fn take(&mut self, event: Event) -> Taken {
        match event {
            Event::Text(text) => self.timeline.text(&text),
            Event::TextEnd => self.timeline.end_text(),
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
                let kept = detail.filter(|_| row.is_some());
                if let (Some(row), Some(detail)) = (row, &kept)
                    && self.opened.rows.contains(&row)
                {
                    self.opened.details.insert(id.clone(), detail.clone());
                }
                return Taken::Tool(kept.map(|detail| (id, detail)));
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

    /// Opens a row of tool calls, and returns those of which [`Self::show`] is to get the details.
    pub(crate) fn open(&mut self, row: usize) -> HashSet<String> {
        self.opened.rows.insert(row);
        self.tools_in(row)
    }

    pub(crate) fn close(&mut self, row: usize) {
        self.opened.rows.remove(&row);
        for tool in self.tools_in(row) {
            self.opened.full.remove(&tool);
            self.opened.details.remove(&tool);
        }
    }

    /// Unless the row was closed again.
    pub(crate) fn show(&mut self, row: usize, details: HashMap<String, Detail>) {
        if self.opened.rows.contains(&row) {
            self.opened.details.extend(details);
        }
    }

    fn tools_in(&self, row: usize) -> HashSet<String> {
        let tools = self.timeline.tools_in(row);
        tools.map(|tool| tool.id.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::detail::Excerpt;
    use redshift_core::timeline::ToolKind;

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
        let mut exchange = Exchange::default();
        assert!(matches!(exchange.take(started("a")), Taken::Quietly));
        let row = exchange.timeline.row_of("a").unwrap();
        let taken = exchange.take(finished("a"));
        assert!(matches!(taken, Taken::Tool(Some((id, _))) if id == "a"));
        assert!(exchange.opened.details.is_empty());
        assert_eq!(exchange.open(row), HashSet::from(["a".to_owned()]));
        exchange.take(started("b"));
        exchange.take(finished("b"));
        assert!(exchange.opened.details.contains_key("b"));
        exchange.close(row);
        exchange.show(
            row,
            HashMap::from([("a".into(), Detail::Text(Excerpt::of("a")))]),
        );
        assert!(
            exchange.opened.details.is_empty(),
            "it was closed meanwhile"
        );
        let unknown = exchange.take(finished("c"));
        assert!(matches!(unknown, Taken::Tool(None)));
    }
}

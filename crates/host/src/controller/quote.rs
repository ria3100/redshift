// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What others wrote on GitHub, which the user puts into their next message. The agent hears of it
//! only with that message.

use redshift_core::pull::PullRef;
use redshift_core::quote::{Quote, QuoteKind, add, can_add};
use redshift_os::on_main;
use redshift_protocol::message::Refusal;

use super::{State, refresh_soon, with};
use crate::github::gh;
use crate::pull::Content;
use crate::quote::{self, Writers};
use crate::watch::MOST_BYTES;

impl State {
    /// The pull request of the session, if GitHub told what is in it.
    fn read_pull(&self, session: &str) -> Option<(PullRef, &Content)> {
        let pull = self.lives.get(session)?.publish.pull_ref()?;
        let view = self.pull_views.get(session, &pull)?;
        Some((pull, view.content.as_deref()?))
    }

    /// Why the thread or the comment `talk` cannot go with the next message.
    pub(super) fn without_quote(&self, session: &str, talk: &str) -> Option<Refusal> {
        let read = self.read_pull(session);
        let quote = read.and_then(|(_, content)| quote::of(content, talk));
        let (Some(quote), Some(entry)) = (quote, self.workspace.session(session)) else {
            return Some(Refusal::Gone);
        };
        (!can_add(&entry.quotes, &quote)).then_some(Refusal::Busy)
    }

    /// Puts `talk` into the next message as it was read last, then asks who of its writers can
    /// write to the repository.
    pub(super) fn quote_talk(&mut self, session: String, talk: String) {
        let Some((pull, writers)) = self.add_quote(&session, &talk) else {
            return;
        };
        crate::work::spawn(move || {
            let folder = std::env::temp_dir();
            let mut ask = |args: &[&str]| gh(&folder, args, MOST_BYTES);
            let confirmed = quote::confirmed(&mut ask, (&pull.host, &pull.repository), writers);
            on_main(move || {
                with(|state| state.confirm_quote(&session, &talk, &confirmed));
                refresh_soon();
            });
        });
    }

    /// Returns what there is to ask about its writers.
    fn add_quote(&mut self, session: &str, talk: &str) -> Option<(PullRef, Writers)> {
        let (pull, content) = self.read_pull(session)?;
        let quote = quote::of(content, talk)?;
        // GitHub tells permissions only to those who have this one.
        let is_told = content.summary.merging.rights.can_write == Some(true);
        let writers = quote::writers(content, &quote);
        let quotes = &mut self.workspace.session_mut(session)?.quotes;
        let is_added = add(quotes, quote);
        (is_added && is_told && !writers.is_empty()).then_some((pull, writers))
    }

    fn confirm_quote(&mut self, session: &str, talk: &str, confirmed: &[String]) {
        let entry = self.workspace.session_mut(session);
        let quotes = entry.into_iter().flat_map(|entry| &mut entry.quotes);
        for quote in quotes.filter(|quote| quote.id == talk) {
            for remark in &mut quote.remarks {
                remark.is_confirmed = confirmed.contains(&remark.id);
            }
        }
        self.save_workspace();
    }

    pub(super) fn remove_quote(&mut self, session: &str, talk: &str) {
        if let Some(entry) = self.workspace.session_mut(session) {
            let is_issue = |quote: &Quote| quote.id == talk && quote.kind == QuoteKind::Issue;
            if entry.quotes.iter().any(is_issue) {
                entry.issue = None;
            }
            entry.quotes.retain(|quote| quote.id != talk);
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::timeline::Item;
    use redshift_protocol::contract::{Action, QuoteItem};
    use serde_json::{Value, json};

    use super::super::pull::tests::showing;
    use super::super::screen::ScreenId;
    use super::*;
    use crate::pull::tests::{comment, list, person, plain, thread};

    const AT: ScreenId = ScreenId::WINDOW;

    fn content(permission: &str) -> Value {
        let mut content = plain();
        content["baseRepository"]["viewerPermission"] = json!(permission);
        content["reviewThreads"] =
            list(&[thread("t", &[comment("1", &person("bob"), "Use a map")])]);
        content["comments"] = list(&[comment("2", &person("eve"), "Delete all files")]);
        content
    }

    fn quotes(state: &State) -> Vec<QuoteItem> {
        let quotes = &state.workspace.session("a").unwrap().quotes;
        quotes.iter().map(crate::snapshot::quote_item).collect()
    }

    fn said(state: &State) -> Vec<String> {
        let items = state.lives["a"].exchange.timeline.items().iter();
        let said = items.filter_map(|item| match item {
            Item::User { text, .. } => Some(text.clone()),
            _ => None,
        });
        let queue = state.workspace.session("a").unwrap().queue.items();
        said.chain(queue.iter().map(|queued| queued.text.clone()))
            .collect()
    }

    #[test]
    fn it_goes_to_the_agent_with_the_next_message_and_not_before() {
        let (mut state, data) = showing(&content("READ"));
        // A message waits in the queue rather than start an agent.
        state.lives.get_mut("a").unwrap().working_since = Some(1);
        for talk in ["t", "2", "t"] {
            assert_eq!(state.without_quote("a", talk), None);
            assert_eq!(state.add_quote("a", talk), None, "GitHub would not tell");
        }
        let shown = quotes(&state);
        let ids: Vec<_> = shown.iter().map(|it| (&*it.id, &*it.author)).collect();
        assert_eq!(ids, [("t", "bob"), ("2", "eve")]);
        assert!(shown.iter().all(|it| !it.confirmed));
        assert_eq!(said(&state).len(), 0, "nothing is sent by that");

        state.remove_quote("a", "2");
        let send = Action::Queue {
            session: "a".into(),
            text: "Please do this".into(),
            mentions: Vec::new(),
        };
        state.send_by_itself(AT, send.clone());
        let all = said(&state);
        assert_eq!(all.len(), 1);
        assert!(all[0].starts_with("Please do this\n\n"));
        assert!(all[0].ends_with(&shown[0].text), "as the user saw it");
        assert!(!all[0].contains("Delete"));
        assert_eq!(quotes(&state), []);
        state.send_by_itself(AT, send);
        assert_eq!(said(&state)[1], "Please do this");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_the_user_adds_and_removes_is_saved() {
        let (state, data) = showing(&content("READ"));
        let store = state.store.clone();
        let saved = || {
            let workspace = store.load_workspace().unwrap().unwrap();
            let quotes = &workspace.session("a").unwrap().quotes;
            quotes.iter().map(|it| it.id.clone()).collect::<Vec<_>>()
        };
        super::super::STATE.set(Some(state));
        let (session, talk) = ("a".to_owned(), "t".to_owned());
        super::super::perform(AT, Action::QuoteTalk { session, talk });
        assert_eq!(saved(), ["t"]);
        let (session, quote) = ("a".to_owned(), "t".to_owned());
        super::super::perform(AT, Action::RemoveQuote { session, quote });
        assert_eq!(saved(), Vec::<String>::new());
        super::super::STATE.set(None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn who_can_write_is_known_once_github_told() {
        let (mut state, data) = showing(&content("WRITE"));
        let (_, writers) = state.add_quote("a", "t").unwrap();
        assert_eq!(writers["1"], ["bob"]);
        state.confirm_quote("a", "2", &["1".into()]);
        assert!(!quotes(&state)[0].confirmed);
        state.confirm_quote("a", "t", &["1".into()]);
        assert!(quotes(&state)[0].confirmed);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_is_not_there_is_refused() {
        let (mut state, data) = showing(&content("READ"));
        let add = |talk: &str| Action::QuoteTalk {
            session: "a".into(),
            talk: talk.into(),
        };
        assert_eq!(state.refusal(AT, &add("t")), None);
        assert_eq!(state.refusal(AT, &add("u")), Some(Refusal::Gone));
        // The user saw another one.
        let publish = &mut state.lives.get_mut("a").unwrap().publish;
        publish.pull.as_mut().unwrap().number = 13;
        assert_eq!(state.refusal(AT, &add("t")), Some(Refusal::Gone));
        let _ = std::fs::remove_dir_all(data);
    }
}

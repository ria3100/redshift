// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! REMOVE BEFORE THE RELEASE, with its call in `redshift_host::controller::load` and the
//! `deserialize_with` and `alias` of `Session::kept`.
//!
//! Settings without a mode are from before new sessions began with what is settled there. They get
//! it once from the sessions, which had it from one another.

pub mod layout;
pub mod schedules;
pub mod symbols;

use serde::{Deserialize, Deserializer};

use crate::settings::{Choice, Settings};
use crate::workspace::Session;

/// Returns whether there is something to save.
pub fn carry_over(settings: &mut Settings, sessions: &[Session]) -> bool {
    if settings.mode.is_some() {
        return false;
    }
    let mut own: Vec<&Session> = sessions
        .iter()
        .filter(|session| session.schedule.is_none() && !session.title.is_empty())
        .filter(|session| session.agent.is_known())
        .collect();
    own.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    let latest = own.first();
    // Neither looser than it was, nor without any question for all sessions to come.
    let mode = latest.map_or_default(|session| session.mode);
    settings.mode = Some(mode.min(crate::workspace::Mode::Auto));
    if settings.agent.is_none() {
        settings.agent = latest.map(|session| session.agent.clone());
    }
    for session in own.into_iter().rev() {
        let choice = Choice {
            model: session.model.clone(),
            effort: session.effort.clone(),
        };
        settings.choose(session.agent.clone(), |old| *old = choice);
    }
    true
}

/// Sessions had the number of only one pull request after which they were kept.
pub fn one_or_more<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        More(Vec<u32>),
        One(Option<u32>),
    }
    Ok(match Kept::deserialize(from)? {
        Kept::More(all) => all,
        Kept::One(one) => one.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentId;
    use crate::workspace::Mode;

    fn session(agent: &AgentId, at: i64, mode: Mode, model: Option<&str>) -> Session {
        Session {
            title: "x".into(),
            mode,
            model: model.map(str::to_owned),
            ..Session::new("p", agent, at)
        }
    }

    #[test]
    fn the_first_settings_are_those_of_the_latest_sessions() {
        let claude = |at, mode, model| session(&AgentId::ClaudeCode, at, mode, model);
        let mut sessions = vec![
            claude(3, Mode::Ask, Some("old")),
            claude(8, Mode::Full, Some("new")),
            session(&AgentId::Antigravity, 5, Mode::Ask, Some("g")),
        ];
        let mut of_schedule = claude(9, Mode::AcceptEdits, Some("s"));
        of_schedule.schedule = Some("s".into());
        let mut unsaid = claude(10, Mode::AcceptEdits, Some("u"));
        unsaid.title.clear();
        sessions.extend([of_schedule, unsaid]);
        let mut settings = Settings::default();
        assert!(carry_over(&mut settings, &sessions));
        assert_eq!(settings.mode, Some(Mode::Auto), "not full access");
        assert_eq!(settings.agent, Some(AgentId::ClaudeCode));
        let model = |agent| settings.choices[&agent].model.clone();
        assert_eq!(model(AgentId::ClaudeCode).as_deref(), Some("new"));
        assert_eq!(model(AgentId::Antigravity).as_deref(), Some("g"));
        let before = settings.clone();
        sessions[1].mode = Mode::Ask;
        assert!(!carry_over(&mut settings, &sessions), "only once");
        assert_eq!(settings, before);
    }

    #[test]
    fn the_one_number_that_was_kept_is_read() {
        let new = Session::new("p", &AgentId::ClaudeCode, 1);
        let mut saved = serde_json::to_value(&new).unwrap();
        assert!(saved.get("kept").is_none());
        for (old, kept) in [(serde_json::json!(12), vec![12]), (().into(), vec![])] {
            saved["kept_after"] = old;
            let session: Session = serde_json::from_value(saved.clone()).unwrap();
            assert_eq!(session.kept, kept);
        }
        let mut session = new;
        session.keep_after(12);
        session.keep_after(13);
        let again: Session =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert_eq!(again.kept, [12, 13]);
    }

    #[test]
    fn a_stricter_mode_and_a_chosen_agent_stay() {
        let sessions = [session(&AgentId::ClaudeCode, 1, Mode::Ask, None)];
        let mut settings = Settings {
            agent: Some(AgentId::Antigravity),
            ..Settings::default()
        };
        assert!(carry_over(&mut settings, &sessions));
        assert_eq!(settings.mode, Some(Mode::Ask));
        assert_eq!(settings.agent, Some(AgentId::Antigravity));
        assert!(settings.choices.is_empty());
        let mut settings = Settings::default();
        assert!(carry_over(&mut settings, &[]));
        assert_eq!((settings.mode, settings.agent), (Some(Mode::Auto), None));
    }
}

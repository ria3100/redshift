// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What an agent's program says about itself: its version, whether the user is signed in, and what
//! it offers. The commands and how their answers are read are here; the app runs them.

use redshift_core::agent::{Effort, Model, Offers};

use crate::{Event, Start, Trouble};

/// How an agent's program answered a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answered {
    /// It ended without a failure.
    pub success: bool,
    /// Its output.
    pub said: String,
    /// Its error output.
    pub complained: String,
}

/// Asks the agent's program something, outside of any project.
pub trait Ask {
    /// Runs it with these arguments and this input, which then ends. `None` if it could not be run or
    /// did not end in time.
    fn run(&mut self, arguments: &[&str], input: &str) -> Option<Answered>;

    /// Has a short conversation. The input stays open while the connection awaits something, for a
    /// program that answers only as long as it can be told more. Returns what was heard until the
    /// program ended or its time was up; `None` if it could not be run.
    fn talk(&mut self, start: Start) -> Option<Vec<Event>>;
}

/// What was found out about an agent whose program is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub version: Option<String>,
    pub standing: Standing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It is signed in, and no reason is known why it would not work.
    Usable,
    TooOld {
        needed: &'static str,
    },
    SignedOut,
    /// Nothing certain can be said.
    Unclear,
}

/// Commands that the user runs in a terminal, as the agent's own documentation has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guide {
    pub install: &'static str,
    pub update: &'static str,
    pub sign_in: &'static str,
    /// The page with that.
    pub page: &'static str,
}

/// Of a version such as `1.6.4` or `1.7.0-beta`.
pub(crate) fn numbers(version: &str) -> Option<[u64; 3]> {
    let version = version.split(['-', '+']).next()?;
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

/// The version in the first word that it says after one of `names`, whichever fits first, and its
/// numbers.
pub(crate) fn version(ask: &mut dyn Ask, names: &[&str]) -> Option<(String, [u64; 3])> {
    let answered = ask
        .run(&["--version"], "")
        .filter(|answered| answered.success)?;
    let said = answered.said.trim_start();
    let said = names.iter().find_map(|name| said.strip_prefix(name))?;
    let word = said.split_whitespace().next()?;
    Some((word.to_owned(), numbers(word)?))
}

/// What a connection told that only looked: all models, the efforts of the default one if it is
/// known, and then each model with its own. `None` if it told no model.
pub(crate) fn offered(heard: &[Event]) -> Option<Offers> {
    let mut offers = Offers::default();
    let mut using = None;
    for event in heard {
        match event {
            Event::Models(models) => offers.models.clone_from(models),
            Event::Using(model) => using = Some(&**model),
            Event::Efforts(efforts) => offers.set_efforts(using, efforts.clone()),
            _ => {}
        }
    }
    (!offers.models.is_empty()).then_some(offers)
}

/// What a connection told that only tried to cut a conversation, as [`crate::Agent::can_cut`]
/// returns it.
pub(crate) fn tried(heard: &[Event]) -> Result<Option<String>, Trouble> {
    let mut trouble = Trouble::NoAnswer;
    for event in heard {
        match event {
            Event::Ready { conversation } => return Ok(conversation.clone()),
            Event::Broken(reason) => trouble = reason.clone(),
            _ => {}
        }
    }
    Err(trouble)
}

/// The name of an effort that has only an ID.
pub(crate) fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// How much a model thinks, as it ends the IDs in a list, from the least on.
const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

/// Reads a list with a line for each model and effort: `some-model-high`, a tab and
/// `Some Model (High)`. Other lines are passed over.
pub(crate) fn listed(text: &str) -> Option<Offers> {
    let mut offers = Offers::default();
    let mut efforts: Vec<(String, usize, Effort)> = Vec::new();
    for line in text.lines() {
        let Some((id, name)) = line.split_once('\t') else {
            continue;
        };
        let (id, name) = (id.trim(), name.trim());
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let model = match apart(id, name) {
            Some((model, rank, effort)) => {
                efforts.push((model.id.clone(), rank, effort));
                model
            }
            None => Model {
                id: id.to_owned(),
                name: name.to_owned(),
            },
        };
        if !offers.models.iter().any(|known| known.id == model.id) {
            offers.models.push(model);
        }
    }
    efforts.sort_by_key(|(_, rank, _)| *rank);
    for model in &offers.models {
        let own = efforts.iter().filter(|(id, _, _)| *id == model.id);
        let own: Vec<Effort> = own.map(|(_, _, effort)| effort.clone()).collect();
        offers.efforts.push((Some(model.id.clone()), own));
    }
    (!offers.models.is_empty()).then_some(offers)
}

/// The model and the effort of a line, if both the ID and the name end with the same effort.
fn apart(id: &str, name: &str) -> Option<(Model, usize, Effort)> {
    let (model, effort) = id.rsplit_once('-')?;
    let rank = EFFORTS.iter().position(|known| *known == effort)?;
    let (title, label) = name.strip_suffix(')')?.rsplit_once(" (")?;
    label.eq_ignore_ascii_case(effort).then(|| {
        let model = Model {
            id: model.to_owned(),
            name: title.to_owned(),
        };
        let effort = Effort {
            id: effort.to_owned(),
            name: label.to_owned(),
        };
        (model, rank, effort)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Program<F>(F);

    impl<F: FnMut(&[&str], &str) -> Option<Answered>> Ask for Program<F> {
        fn run(&mut self, arguments: &[&str], input: &str) -> Option<Answered> {
            (self.0)(arguments, input)
        }

        fn talk(&mut self, _start: Start) -> Option<Vec<Event>> {
            None
        }
    }

    /// A program that answers commands like this.
    pub(crate) fn answering(answer: impl FnMut(&[&str], &str) -> Option<Answered>) -> impl Ask {
        Program(answer)
    }

    /// A program that answers these commands, and none other.
    pub(crate) fn program(answers: &[(&str, bool, &str)]) -> impl Ask {
        answering(move |arguments, _| {
            let command = arguments.join(" ");
            let (_, success, said) = answers.iter().find(|(known, _, _)| *known == command)?;
            Some(Answered {
                success: *success,
                said: if *success {
                    (*said).to_owned()
                } else {
                    String::new()
                },
                complained: if *success {
                    String::new()
                } else {
                    (*said).to_owned()
                },
            })
        })
    }

    #[test]
    fn only_a_version_in_numbers_is_one() {
        for (text, expected) in [
            ("1.6.4\n", Some([1, 6, 4])),
            ("2.1.358 (Claude Code)", Some([2, 1, 358])),
            ("1.7.0-beta.1", Some([1, 7, 0])),
            ("version 1.6.4", None),
            ("1.6", None),
            ("", None),
        ] {
            let found = version(&mut program(&[("--version", true, text)]), &[""]);
            assert_eq!(found.map(|(_, numbers)| numbers), expected, "{text}");
        }
        assert_eq!(
            version(&mut program(&[("--version", false, "1.6.4")]), &[""]),
            None
        );
        assert_eq!(version(&mut program(&[]), &[""]), None);
        let named = |text| version(&mut program(&[("--version", true, text)]), &["codex-cli "]);
        let found = named("codex-cli 0.180.0\n").map(|(text, _)| text);
        assert_eq!(found.as_deref(), Some("0.180.0"));
        assert_eq!(named("0.180.0"), None, "another program");
    }

    #[test]
    fn a_list_is_split_into_models_and_efforts() {
        let offers = listed(
            "Fetching available models...\n\
             gemini-4-neon-high\tGemini Neon (High)\n\
             gemini-4-neon-xhigh\tGemini Neon (XHigh)\n\
             gemini-4-neon-low\tGemini Neon (Low)\n\
             gemini-pro-orchestrator-neon\tOrchestrator (Neon)\n\
             plain-high\tPlain\n",
        )
        .unwrap();
        let models: Vec<_> = offers.models.iter().map(|m| (&*m.id, &*m.name)).collect();
        let expected = [
            ("gemini-4-neon", "Gemini Neon"),
            ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
            ("plain-high", "Plain"),
        ];
        assert_eq!(models, expected);
        let efforts = |model| -> Vec<&str> {
            let efforts = offers.efforts_of(Some(model)).iter();
            efforts.map(|effort| &*effort.id).collect()
        };
        assert_eq!(efforts("gemini-4-neon"), ["low", "high", "xhigh"]);
        assert_eq!(efforts("gemini-pro-orchestrator-neon"), [""; 0]);
        assert_eq!(listed("Error: no network\n"), None);
    }
}

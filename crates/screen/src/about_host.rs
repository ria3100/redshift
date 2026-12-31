// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is asked about the host: the words, and what each choice stands for.

use std::path::Path;

use redshift_i18n::tr;
use redshift_protocol::message::Choice;

use crate::connection::{Agents, Trouble, Who};
use crate::dialog::Dialog;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// There is no connection. Without one the app has nothing to show.
    Trouble(Trouble),
    /// The user wants to end the host of [`Trouble::Other`], which may be at work.
    Ending(Trouble),
    /// The host does not answer. `is_shared` is whether other machines lose it too.
    Silence { is_shared: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    TriesAgain,
    Quits,
    /// The other host is to end. The user is asked once more.
    Ends,
    /// It is, after that.
    Agrees,
    /// Back to what was asked before.
    Returns,
    Waits,
    Restarts,
}

/// What only the processes tell, right before the user is asked.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    /// Of the host that [`Question::who`] names.
    pub pid: Option<i32>,
    /// How many agents run, if [`Question::counts`].
    pub agents: usize,
}

impl Question {
    /// The host that the user may have to end by hand.
    pub fn who(&self) -> Option<Who> {
        match self {
            Self::Trouble(Trouble::Stuck) => Some(Who::Last),
            Self::Trouble(Trouble::OtherStuck(who)) => Some(*who),
            _ => None,
        }
    }

    /// Whether the host could not say how many agents work.
    pub fn counts(&self) -> bool {
        let running = Agents::Running;
        matches!(self, Self::Ending(Trouble::Other { agents, .. }) if *agents == running)
    }

    pub fn dialog(&self, facts: Facts) -> Dialog<Answer> {
        match self {
            Self::Trouble(Trouble::Other { program, .. }) => other(program),
            Self::Trouble(trouble) => missing(trouble, facts.pid),
            Self::Ending(trouble) => ending(trouble, facts.agents),
            Self::Silence { is_shared } => silence(*is_shared),
        }
    }
}

fn missing(trouble: &Trouble, pid: Option<i32>) -> Dialog<Answer> {
    let message = match (trouble, pid) {
        (Trouble::Stranger, _) => tr!("host-stranger-message"),
        (Trouble::Stuck, Some(pid)) => tr!("host-stuck-message", pid = pid.to_string()),
        (Trouble::OtherStuck(_), Some(pid)) => {
            tr!("host-other-stuck-message", pid = pid.to_string())
        }
        _ => tr!("host-missing-message"),
    };
    Dialog {
        title: tr!("host-missing-title"),
        message,
        choices: vec![
            (
                Choice::Safe {
                    label: tr!("host-retry"),
                },
                Answer::TriesAgain,
            ),
            (
                Choice::Safe {
                    label: tr!("dialog-quit-button"),
                },
                Answer::Quits,
            ),
        ],
        otherwise: Answer::Quits,
    }
}

fn other(program: &Path) -> Dialog<Answer> {
    // The app that it is from.
    let bundle = program.ancestors().find(|folder| {
        let extension = folder.extension();
        extension.is_some_and(|extension| extension == "app")
    });
    let shown = bundle.unwrap_or(program).display().to_string();
    Dialog {
        title: tr!("host-other-title"),
        message: tr!("host-other-message", program = shown),
        choices: vec![
            (
                Choice::Safe {
                    label: tr!("host-retry"),
                },
                Answer::TriesAgain,
            ),
            (
                Choice::Destructive {
                    label: tr!("host-other-end"),
                },
                Answer::Ends,
            ),
            (
                Choice::Safe {
                    label: tr!("dialog-quit-button"),
                },
                Answer::Quits,
            ),
        ],
        otherwise: Answer::Quits,
    }
}

/// `running` is how many agents run, for a host that cannot say how many of them work.
fn ending(trouble: &Trouble, running: usize) -> Dialog<Answer> {
    let message = match trouble {
        Trouble::Other {
            agents: Agents::Working(count),
            ..
        } if *count > 0 => tr!("host-other-working", count = *count),
        Trouble::Other {
            agents: Agents::Running,
            ..
        } if running > 0 => tr!("host-other-running", count = running),
        _ => tr!("host-other-idle"),
    };
    Dialog {
        title: tr!("host-other-end-title"),
        message,
        choices: vec![
            (
                Choice::Cancel {
                    label: tr!("dialog-cancel"),
                },
                Answer::Returns,
            ),
            (
                Choice::Destructive {
                    label: tr!("host-other-end-button"),
                },
                Answer::Agrees,
            ),
        ],
        otherwise: Answer::Returns,
    }
}

fn silence(is_shared: bool) -> Dialog<Answer> {
    let mut message = tr!("host-silent-message");
    if is_shared {
        message = format!("{message}\n\n{}", tr!("host-silent-shared"));
    }
    Dialog {
        title: tr!("host-silent-title"),
        message,
        choices: vec![
            (
                Choice::Cancel {
                    label: tr!("host-silent-wait"),
                },
                Answer::Waits,
            ),
            (
                Choice::Destructive {
                    label: tr!("host-silent-restart"),
                },
                Answer::Restarts,
            ),
        ],
        otherwise: Answer::Waits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn other_host(agents: Agents) -> Trouble {
        let program = "/Old/Redshift.app/Contents/MacOS/redshift".into();
        Trouble::Other { program, agents }
    }

    fn message(question: &Question, pid: Option<i32>, agents: usize) -> String {
        question.dialog(Facts { pid, agents }).message
    }

    #[test]
    fn the_user_reads_which_process_to_end() {
        let stuck = Question::Trouble(Trouble::Stuck);
        let other = Question::Trouble(Trouble::OtherStuck(Who::Other));
        assert_eq!(stuck.who(), Some(Who::Last));
        assert_eq!(other.who(), Some(Who::Other));
        assert_eq!(
            message(&stuck, Some(4242), 0),
            tr!("host-stuck-message", pid = "4242")
        );
        assert_eq!(
            message(&other, Some(4242), 0),
            tr!("host-other-stuck-message", pid = "4242")
        );
        // It is gone by now.
        for question in [stuck, other, Question::Trouble(Trouble::NoHost)] {
            assert_eq!(message(&question, None, 0), tr!("host-missing-message"));
        }
        let stranger = Question::Trouble(Trouble::Stranger);
        assert_eq!(message(&stranger, None, 0), tr!("host-stranger-message"));
    }

    #[test]
    fn another_host_is_told_of_by_its_app() {
        let within = Question::Trouble(other_host(Agents::Running));
        assert_eq!(
            message(&within, None, 0),
            tr!("host-other-message", program = "/Old/Redshift.app")
        );
        let program = "/usr/local/bin/redshift-host";
        let alone = Question::Trouble(Trouble::Other {
            program: program.into(),
            agents: Agents::Running,
        });
        assert_eq!(
            message(&alone, None, 0),
            tr!("host-other-message", program = program)
        );
    }

    #[test]
    fn before_a_host_ends_the_user_reads_what_that_cuts_off() {
        let says = |agents, running| message(&Question::Ending(other_host(agents)), None, running);
        assert_eq!(says(Agents::Working(0), 9), tr!("host-other-idle"));
        assert_eq!(
            says(Agents::Working(2), 9),
            tr!("host-other-working", count = 2)
        );
        assert_eq!(says(Agents::Running, 0), tr!("host-other-idle"));
        assert_eq!(
            says(Agents::Running, 3),
            tr!("host-other-running", count = 3)
        );
        assert!(Question::Ending(other_host(Agents::Running)).counts());
        assert!(!Question::Ending(other_host(Agents::Working(1))).counts());
        assert!(!Question::Trouble(other_host(Agents::Running)).counts());
    }

    #[test]
    fn other_machines_are_told_of_only_if_there_are_some() {
        let says = |is_shared| message(&Question::Silence { is_shared }, None, 0);
        assert!(!says(false).contains(&tr!("host-silent-shared")));
        assert!(says(true).contains(&tr!("host-silent-shared")));
    }

    #[test]
    fn nothing_ends_by_return_or_esc() {
        for question in [
            Question::Trouble(Trouble::NoHost),
            Question::Trouble(other_host(Agents::Running)),
            Question::Ending(other_host(Agents::Running)),
            Question::Silence { is_shared: false },
        ] {
            let dialog = question.dialog(Facts::default());
            let ends = [Answer::Ends, Answer::Agrees, Answer::Restarts];
            assert!(!ends.contains(&dialog.answer(0)), "{question:?}");
            assert!(!ends.contains(&dialog.answer(9)), "{question:?}");
            for (choice, answer) in &dialog.choices {
                let is_destructive = matches!(choice, Choice::Destructive { .. });
                assert_eq!(is_destructive, ends.contains(answer));
            }
        }
    }
}

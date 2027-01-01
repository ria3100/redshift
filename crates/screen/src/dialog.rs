// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is asked before the app quits or updates: the words, and what each choice stands
//! for.

use redshift_i18n::tr;
use redshift_protocol::contract::Departure;
use redshift_protocol::message::{Choice, Work};

use crate::quitting::{Answer, question, stays};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog<A = Answer> {
    pub title: String,
    pub message: String,
    /// Return stands for the first, which is a safe one.
    pub choices: Vec<(Choice, A)>,
    /// If the user made none of them.
    pub otherwise: A,
}

impl<A: Copy> Dialog<A> {
    /// What the choice at this position stands for.
    pub fn answer(&self, position: usize) -> A {
        let choice = self.choices.get(position);
        choice.map_or(self.otherwise, |(_, answer)| *answer)
    }
}

impl Dialog {
    /// About something that cannot be taken back.
    fn confirm(title: String, message: String, button: String) -> Self {
        Self {
            title,
            message,
            choices: vec![
                (
                    Choice::Cancel {
                        label: tr!("dialog-cancel"),
                    },
                    Answer::Cancel,
                ),
                (Choice::Destructive { label: button }, Answer::Now),
            ],
            otherwise: Answer::Cancel,
        }
    }

    /// About work that something could wait for.
    fn about_work(title: String, message: String, when_done: String, now: String) -> Self {
        let choices = choices(when_done, now).into_iter().enumerate();
        Self {
            title,
            message,
            choices: choices
                .map(|(position, choice)| (choice, chosen(position)))
                .collect(),
            otherwise: Answer::Cancel,
        }
    }

    /// The app was asked to quit, and `work` would be cut off. `is_logout` is whether macOS waits for
    /// it to end the login: it would be held up by waiting for the work.
    pub fn before_quitting(work: &Work, is_logout: bool) -> Self {
        let message = question(work, &Departure::Quit);
        if !work.has_running() {
            Self::before_losing(work, &Departure::Quit)
        } else if !work.goes_on() {
            // Programs in shells are not waited for.
            let title = tr!("dialog-quit-shells-title");
            Self::confirm(title, message, tr!("dialog-quit-button"))
        } else if is_logout {
            let title = tr!("dialog-quit-title-now");
            Self::confirm(title, message, tr!("dialog-quit-now"))
        } else {
            Self::about_work(
                tr!("dialog-quit-title"),
                message,
                tr!("dialog-quit-when-done"),
                tr!("dialog-quit-now"),
            )
        }
    }

    /// What the user typed in a sheet or a dialog of the app would be lost.
    pub fn before_discarding() -> Self {
        Self::about_discarding(tr!("dialog-discard-quit"))
    }

    /// As well, and the host is gone. To keep it, that starts again.
    pub fn before_discarding_without_host() -> Self {
        Self::about_discarding(tr!("dialog-discard-stopped"))
    }

    fn about_discarding(message: String) -> Self {
        let keep = Choice::Cancel {
            label: tr!("dialog-discard-keep"),
        };
        let discard = Choice::Destructive {
            label: tr!("dialog-discard-button"),
        };
        Self {
            title: tr!("dialog-discard-title"),
            message,
            choices: vec![(keep, Answer::Cancel), (discard, Answer::Now)],
            otherwise: Answer::Cancel,
        }
    }

    /// Some changes cannot be saved, and would be lost.
    pub fn before_losing(work: &Work, purpose: &Departure) -> Self {
        match purpose {
            Departure::Quit => Self::confirm(
                tr!("dialog-quit-unsaved-title"),
                tr!("dialog-quit-unsaved-message"),
                tr!("dialog-quit-button"),
            ),
            Departure::Update => {
                let mut lines: Vec<_> = stays(work, purpose).into_iter().collect();
                lines.push(tr!("update-unsaved-message"));
                let title = tr!("update-unsaved-title");
                Self::confirm(title, lines.join("\n"), tr!("update-button"))
            }
        }
    }

    /// The user wants to install an update. `None` if that cuts off nothing.
    pub fn before_updating(work: &Work) -> Option<Self> {
        let purpose = Departure::Update;
        if work.goes_on() {
            Some(Self::about_update(work))
        } else if !work.shells.is_empty() {
            let title = tr!("update-shells-title");
            let message = question(work, &purpose);
            Some(Self::confirm(title, message, tr!("update-button")))
        } else if work.is_unsaved {
            Some(Self::before_losing(work, &purpose))
        } else {
            stays(work, &purpose).map(|message| Self {
                title: tr!("update-stays-title"),
                message,
                choices: vec![
                    (
                        Choice::Safe {
                            label: tr!("update-button"),
                        },
                        Answer::Now,
                    ),
                    (
                        Choice::Cancel {
                            label: tr!("dialog-cancel"),
                        },
                        Answer::Cancel,
                    ),
                ],
                otherwise: Answer::Cancel,
            })
        }
    }

    /// Whether an update waits for the work, also if that is done by now.
    pub fn about_update(work: &Work) -> Self {
        Self::about_work(
            tr!("update-title"),
            question(work, &Departure::Update),
            tr!("update-later"),
            tr!("update-now"),
        )
    }

    /// The host does not say that it has what the user wrote. It may still have all of it.
    pub fn while_parting() -> Self {
        Self {
            title: tr!("dialog-part-title"),
            message: tr!("dialog-part-message"),
            choices: vec![
                (
                    Choice::Cancel {
                        label: tr!("dialog-part-wait"),
                    },
                    Answer::Cancel,
                ),
                (
                    Choice::Destructive {
                        label: tr!("dialog-quit-button"),
                    },
                    Answer::Now,
                ),
            ],
            otherwise: Answer::Cancel,
        }
    }
}

/// What the user can choose from while work goes on. The app's own words are for waiting and for
/// not waiting.
fn choices(when_done: String, now: String) -> [Choice; 3] {
    [
        Choice::Safe { label: when_done },
        Choice::Cancel {
            label: tr!("dialog-cancel"),
        },
        Choice::Destructive { label: now },
    ]
}

/// What the position in [`choices`] stands for.
fn chosen(position: usize) -> Answer {
    match position {
        0 => Answer::WhenDone,
        2 => Answer::Now,
        _ => Answer::Cancel,
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::message::Running;

    use super::*;

    fn works() -> Work {
        Work {
            agents: 1,
            ..Work::default()
        }
    }

    fn in_shell() -> Work {
        let program = Running {
            id: "1".into(),
            name: "vim".into(),
        };
        Work {
            shells: vec![vec![program]],
            ..Work::default()
        }
    }

    fn unsaved() -> Work {
        Work {
            is_unsaved: true,
            ..Work::default()
        }
    }

    fn answers(dialog: &Dialog) -> Vec<Answer> {
        let positions = 0..dialog.choices.len();
        positions.map(|position| dialog.answer(position)).collect()
    }

    #[test]
    fn only_work_that_ends_by_itself_can_be_waited_for_and_not_as_the_login_ends() {
        let two = [Answer::Cancel, Answer::Now];
        let three = [Answer::WhenDone, Answer::Cancel, Answer::Now];
        for (work, is_logout, title, expected) in [
            (works(), false, tr!("dialog-quit-title"), &three[..]),
            (works(), true, tr!("dialog-quit-title-now"), &two),
            (in_shell(), false, tr!("dialog-quit-shells-title"), &two),
            (in_shell(), true, tr!("dialog-quit-shells-title"), &two),
            (unsaved(), false, tr!("dialog-quit-unsaved-title"), &two),
        ] {
            let dialog = Dialog::before_quitting(&work, is_logout);
            assert_eq!(dialog.title, title);
            assert_eq!(answers(&dialog), expected, "{title}");
        }
    }

    #[test]
    fn an_update_asks_only_about_what_it_cuts_off() {
        assert_eq!(Dialog::before_updating(&Work::default()), None);
        let stays = Work {
            stays: vec!["Server".into()],
            ..Work::default()
        };
        for (work, title, expected) in [
            (works(), tr!("update-title"), 3),
            (in_shell(), tr!("update-shells-title"), 2),
            (unsaved(), tr!("update-unsaved-title"), 2),
            (stays, tr!("update-stays-title"), 2),
        ] {
            let dialog = Dialog::before_updating(&work).unwrap();
            let answers = answers(&dialog);
            assert_eq!((dialog.title, answers.len()), (title, expected));
            assert!(answers.contains(&Answer::Now) && answers.contains(&Answer::Cancel));
        }
    }

    #[test]
    fn return_and_esc_never_stop_the_work_or_lose_something() {
        let all = [
            Dialog::before_quitting(&works(), false),
            Dialog::before_quitting(&works(), true),
            Dialog::before_quitting(&in_shell(), false),
            Dialog::before_losing(&unsaved(), &Departure::Quit),
            Dialog::before_losing(&unsaved(), &Departure::Update),
            Dialog::about_update(&works()),
            Dialog::while_parting(),
        ];
        for dialog in all {
            assert_ne!(dialog.answer(0), Answer::Now, "{}", dialog.title);
            assert_eq!(dialog.answer(9), Answer::Cancel);
            for (choice, answer) in &dialog.choices {
                let is_destructive = matches!(choice, Choice::Destructive { .. });
                assert_eq!(is_destructive, *answer == Answer::Now);
            }
        }
    }

    #[test]
    fn an_update_that_loses_changes_also_names_the_commands_that_stop() {
        let work = Work {
            stays: vec!["Server".into()],
            ..unsaved()
        };
        let message = Dialog::before_updating(&work).unwrap().message;
        let stays = tr!("update-stays", names = "Server");
        assert_eq!(
            message,
            format!("{stays}\n{}", tr!("update-unsaved-message"))
        );
        let quits = Dialog::before_losing(&work, &Departure::Quit);
        assert_eq!(quits.message, tr!("dialog-quit-unsaved-message"));
    }

    #[test]
    fn esc_cancels_and_only_the_button_stops_the_work() {
        for (at, choice) in choices("Later".into(), "Now".into()).iter().enumerate() {
            let expected = match choice {
                Choice::Safe { .. } => Answer::WhenDone,
                Choice::Cancel { .. } => Answer::Cancel,
                Choice::Destructive { .. } => Answer::Now,
            };
            assert_eq!(chosen(at), expected);
        }
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How the app comes to quit: what follows from what the user, macOS and the host say. Doing it is
//! up to the app.

use redshift_i18n::tr;
use redshift_protocol::contract::Departure;
use redshift_protocol::message::{Choice, Wish, Work};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    No,
    /// The user is asked.
    Asks,
    /// The host ends all work.
    Ends,
    /// The host is to keep what is written in the window, and goes on.
    Parts,
    /// So it does, but the user asked for it elsewhere.
    Stops,
    /// There is nothing to end.
    Leaves,
}

#[derive(Default)]
pub struct Quitting {
    stage: Stage,
    /// What the app does once the work is done. The host waits for that.
    wish: Option<Wish>,
    /// The programs in shells that the user was told of when asked last.
    told: Vec<String>,
    /// The user has said that the app may do this next, also if work is stopped for it.
    agreed: Option<Departure>,
    /// The host was told that the user is in a dialog.
    is_in_use: bool,
}

/// What comes next when the app was asked to quit.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// It quits.
    Quit,
    /// It quits once the host has answered.
    Wait,
    /// The host is told that the app leaves it to its work.
    Part,
    /// The user is asked.
    Ask,
    /// The host is told to end.
    End,
    /// It does not quit now, but once the work is done.
    Depart(Wish),
    Stay,
}

/// What the user says to the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    WhenDone,
    Now,
    Cancel,
}

/// What follows from the end of the work.
#[derive(Debug, PartialEq)]
pub enum Done {
    /// The user changed their mind, or is about to.
    Nothing,
    /// The user is in a dialog. The host is told, and if that `is_new`, the app looks from now on
    /// whether they still are.
    InUse {
        is_new: bool,
    },
    Go(Departure),
}

/// Whether the user still is in a dialog that the host was told of.
#[derive(Debug, PartialEq)]
pub enum Use {
    Goes,
    /// The host waits anew.
    Ended(Wish),
    /// Nothing waits for it any more.
    Moot,
}

/// What a host is told that lets the app in. One that is new does not know of it.
#[derive(Debug, PartialEq)]
pub enum Greeting {
    End,
    Part,
    Go(Option<Wish>),
}

impl Quitting {
    /// No dialog of the host may open.
    pub fn has_begun(&self) -> bool {
        self.stage != Stage::No
    }

    /// The user quits, and the host is to end.
    pub fn is_ending(&self) -> bool {
        self.stage == Stage::Ends
    }

    pub fn is_parting(&self) -> bool {
        self.stage == Stage::Parts
    }

    /// The app quits, whatever becomes of the host.
    pub fn is_leaving(&self) -> bool {
        matches!(self.stage, Stage::Stops | Stage::Leaves)
    }

    /// macOS asks the app to quit. `parts` is whether the host goes on without it, else
    /// `work` would be cut off.
    pub fn asked(&mut self, parts: bool, work: &Work) -> Reply {
        let agreed = self.agreed.take();
        let (stage, step) = match self.stage {
            Stage::Ends | Stage::Parts => return Reply::Wait,
            Stage::Stops | Stage::Leaves => return Reply::Quit,
            // The new app needs a host of its own.
            _ if agreed == Some(Departure::Update) => (Stage::Ends, Reply::End),
            _ if parts => {
                self.wish = None;
                (Stage::Parts, Reply::Part)
            }
            _ if work.needs_consent() && agreed.is_none() => {
                self.told = work.programs();
                (Stage::Asks, Reply::Ask)
            }
            _ => (Stage::Ends, Reply::End),
        };
        self.stage = stage;
        step
    }

    pub fn answered(&mut self, answer: Answer) -> Reply {
        match self.stage {
            // The host was stopped meanwhile.
            Stage::Stops | Stage::Leaves => return Reply::Quit,
            Stage::Ends | Stage::Parts => return Reply::Wait,
            Stage::No | Stage::Asks => {}
        }
        self.stage = Stage::No;
        match answer {
            Answer::WhenDone => Reply::Depart(Wish {
                purpose: Departure::Quit,
                agreed: std::mem::take(&mut self.told),
            }),
            Answer::Now => {
                self.stage = Stage::Ends;
                Reply::End
            }
            // What was wished before stays.
            Answer::Cancel => Reply::Stay,
        }
    }

    /// Whether changes that cannot be saved are lost if the user no longer waits for the work.
    /// `parts` is as in [`Self::asked`].
    pub fn would_lose(&self, parts: bool, work: &Work) -> bool {
        work.is_unsaved && (!parts || self.is_to_update())
    }

    /// It waits for the work to update then.
    pub fn is_to_update(&self) -> bool {
        let wish = self.wish.as_ref();
        wish.is_some_and(|wish| wish.purpose == Departure::Update)
    }

    pub fn wish_for(&mut self, wish: Wish) {
        self.wish = Some(wish);
    }

    pub fn forget_wish(&mut self) {
        self.wish = None;
    }

    pub fn set_agreed(&mut self, agreed: Option<Departure>) {
        self.agreed = agreed;
    }

    /// The host says that the work is done. `is_busy` is whether the user is in a dialog or a menu.
    pub fn work_is_done(&mut self, is_busy: bool) -> Done {
        match self.wish.clone() {
            Some(_) if self.stage == Stage::No && is_busy => Done::InUse {
                is_new: !std::mem::replace(&mut self.is_in_use, true),
            },
            Some(wish) if self.stage == Stage::No => {
                self.go();
                Done::Go(wish.purpose)
            }
            _ => Done::Nothing,
        }
    }

    /// Whether the user, who was in a dialog as the work was done, still is.
    pub fn look_at_use(&mut self, is_busy: bool) -> Use {
        let Some(wish) = self.wish.clone() else {
            self.is_in_use = false;
            return Use::Moot;
        };
        if is_busy || self.stage != Stage::No {
            return Use::Goes;
        }
        self.is_in_use = false;
        Use::Ended(wish)
    }

    /// Goes on with what was wished for. The user is not asked again.
    pub fn go(&mut self) -> Option<Departure> {
        self.agreed = self.wish.take().map(|wish| wish.purpose);
        self.agreed.clone()
    }

    /// The user stopped the host from elsewhere. Returns whether the app did not know yet that it
    /// quits.
    pub fn host_stopped(&mut self) -> bool {
        let is_new = !self.is_ending() && !self.is_leaving();
        if is_new {
            self.stage = Stage::Stops;
        }
        is_new
    }

    pub fn leave(&mut self) {
        self.stage = Stage::Leaves;
    }

    pub fn welcomed(&self) -> Greeting {
        match self.stage {
            Stage::Ends => Greeting::End,
            Stage::Parts => Greeting::Part,
            _ => Greeting::Go(self.wish.clone()),
        }
    }
}

/// What goes on, and what becomes of it by `purpose`, in lines for the user.
fn lines(work: &Work, purpose: &Departure) -> Vec<String> {
    let mut lines = Vec::new();
    if work.agents > 0 {
        lines.push(tr!("dialog-quit-agents", count = work.agents));
    }
    if work.waiting > 0 {
        lines.push(tr!("dialog-quit-waiting", count = work.waiting));
    }
    if !work.runs.is_empty() {
        lines.push(tr!("dialog-quit-runs", names = work.runs.join(", ")));
    }
    if work.has_others {
        lines.push(tr!("dialog-quit-others"));
    }
    lines.extend(stays(work, purpose));
    lines.extend(shells(work));
    if work.booked > 0 {
        lines.push(tr!("dialog-quit-booked", count = work.booked));
    }
    lines
}

/// What the user can choose from while work goes on. The app's own words are for waiting and for
/// not waiting.
pub fn choices(when_done: String, now: String) -> [Choice; 3] {
    [
        Choice::Safe(when_done),
        Choice::Cancel(tr!("dialog-cancel")),
        Choice::Destructive(now),
    ]
}

/// What the position in [`choices`] stands for.
pub fn chosen(position: usize) -> Answer {
    match position {
        0 => Answer::WhenDone,
        2 => Answer::Now,
        _ => Answer::Cancel,
    }
}

/// What goes on, and what becomes of it if `purpose` does not wait for it.
pub fn question(work: &Work, purpose: &Departure) -> String {
    let mut parts = lines(work, purpose);
    if !work.shells.is_empty() {
        parts.push(tr!("dialog-quit-shells-message"));
    }
    parts.extend(match (purpose, work.goes_on(), work.is_unsaved) {
        (Departure::Quit, true, true) => Some(tr!("dialog-quit-message-unsaved")),
        (Departure::Quit, true, false) => Some(tr!("dialog-quit-message")),
        (Departure::Quit, false, true) => Some(tr!("dialog-quit-unsaved-message")),
        (Departure::Update, true, true) => Some(tr!("update-message-unsaved")),
        (Departure::Update, true, false) => Some(tr!("update-message")),
        (Departure::Update, false, true) => Some(tr!("update-unsaved-message")),
        (_, false, false) => None,
    });
    parts.join("\n")
}

/// The commands that do not end by themselves, if there are any.
pub fn stays(work: &Work, purpose: &Departure) -> Option<String> {
    let names = work.stays.join(", ");
    (!names.is_empty()).then(|| match purpose {
        Departure::Quit => tr!("dialog-quit-stays", names = names),
        Departure::Update => tr!("update-stays", names = names),
    })
}

/// The programs in shells, if there are any.
fn shells(work: &Work) -> Option<String> {
    let names = work.in_shells().join(", ");
    (!names.is_empty()).then(|| tr!("dialog-quit-shells", names = names))
}

#[cfg(test)]
mod tests {
    use redshift_protocol::message::Running;

    use super::*;

    fn wish(purpose: Departure) -> Wish {
        Wish {
            purpose,
            agreed: Vec::new(),
        }
    }

    fn program(name: &str) -> Running {
        Running {
            id: format!("id of {name}"),
            name: name.into(),
        }
    }

    fn works() -> Work {
        Work {
            agents: 1,
            ..Work::default()
        }
    }

    fn unsaved() -> Work {
        Work {
            is_unsaved: true,
            ..Work::default()
        }
    }

    fn asking() -> Quitting {
        let mut quitting = Quitting::default();
        assert_eq!(quitting.asked(false, &works()), Reply::Ask);
        assert!(quitting.has_begun());
        quitting
    }

    #[test]
    fn the_user_is_asked_only_if_something_would_be_cut_off() {
        let mut quitting = Quitting::default();
        assert_eq!(quitting.asked(false, &Work::default()), Reply::End);
        assert!(quitting.is_ending());
        assert_eq!(
            quitting.asked(false, &works()),
            Reply::Wait,
            "it quits already"
        );
    }

    #[test]
    fn programs_in_shells_are_asked_about_and_commands_that_stay_are_not() {
        let stays = Work {
            stays: vec!["Server".into()],
            ..Work::default()
        };
        assert_eq!(Quitting::default().asked(false, &stays), Reply::End);
        let shells = Work {
            shells: vec![vec![program("vim")]],
            ..Work::default()
        };
        assert!(!shells.goes_on(), "they are not waited for");
        assert_eq!(Quitting::default().asked(false, &shells), Reply::Ask);
        assert_eq!(Quitting::default().asked(true, &shells), Reply::Part);
    }

    #[test]
    fn the_question_says_what_is_lost() {
        let programs = Work {
            shells: vec![vec![program("vim")]],
            ..Work::default()
        };
        let both = Work {
            is_unsaved: true,
            ..programs.clone()
        };
        for purpose in [Departure::Quit, Departure::Update] {
            let loss = tr!("dialog-quit-shells-message");
            assert!(question(&programs, &purpose).ends_with(&loss));
            let all = Work {
                agents: 1,
                ..both.clone()
            };
            for work in [&both, &all] {
                assert!(question(work, &purpose).contains(&format!("{loss}\n")));
            }
        }
    }

    #[test]
    fn the_user_is_asked_once_before_unsaved_changes_are_lost() {
        let mut quitting = Quitting::default();
        assert_eq!(quitting.asked(false, &unsaved()), Reply::Ask);
        assert_eq!(quitting.answered(Answer::Cancel), Reply::Stay);
        assert_eq!(quitting.asked(true, &unsaved()), Reply::Part);

        let mut quitting = Quitting::default();
        quitting.wish_for(wish(Departure::Quit));
        assert!(quitting.would_lose(false, &unsaved()));
        assert!(!quitting.would_lose(true, &unsaved()), "the host goes on");
        assert!(!quitting.would_lose(false, &works()));
        // The user agreed to that.
        quitting.go();
        assert_eq!(quitting.asked(false, &unsaved()), Reply::End);

        let mut quitting = Quitting::default();
        quitting.wish_for(wish(Departure::Update));
        assert!(quitting.would_lose(true, &unsaved()), "the host ends");
    }

    #[test]
    fn the_user_agrees_only_to_end_the_programs_that_the_question_named() {
        let mut quitting = Quitting::default();
        let work = Work {
            shells: vec![vec![program("sleep")], vec![program("vim")]],
            ..works()
        };
        assert_eq!(quitting.asked(false, &work), Reply::Ask);
        let wish = Wish {
            purpose: Departure::Quit,
            agreed: vec!["id of sleep".into(), "id of vim".into()],
        };
        assert_eq!(quitting.answered(Answer::WhenDone), Reply::Depart(wish));
        quitting.asked(false, &works());
        let none = Reply::Depart(super::tests::wish(Departure::Quit));
        assert_eq!(quitting.answered(Answer::WhenDone), none);
    }

    #[test]
    fn each_answer_has_its_way() {
        let mut quitting = asking();
        assert_eq!(quitting.answered(Answer::Now), Reply::End);
        assert!(quitting.is_ending());

        let mut quitting = asking();
        assert_eq!(quitting.answered(Answer::Cancel), Reply::Stay);
        assert!(!quitting.has_begun() && quitting.wish.as_ref().is_none());

        let mut quitting = asking();
        assert_eq!(
            quitting.answered(Answer::WhenDone),
            Reply::Depart(wish(Departure::Quit))
        );
        assert!(!quitting.has_begun(), "the window can be used");
    }

    #[test]
    fn the_wish_leads_to_the_end_without_another_question() {
        for purpose in [Departure::Quit, Departure::Update] {
            let mut quitting = Quitting::default();
            quitting.wish_for(wish(purpose.clone()));
            assert_eq!(quitting.work_is_done(false), Done::Go(purpose));
            assert_eq!(quitting.work_is_done(false), Done::Nothing, "once");
            // Something may have begun just now.
            assert_eq!(quitting.asked(false, &works()), Reply::End);
        }
    }

    #[test]
    fn a_host_that_is_shared_by_then_stays_unless_the_app_updates() {
        for (purpose, is_shared, reply) in [
            (Departure::Quit, true, Reply::Part),
            (Departure::Quit, false, Reply::End),
            (Departure::Update, true, Reply::End),
            (Departure::Update, false, Reply::End),
        ] {
            // Once the work is done, or as the user does not wait for that.
            for is_now in [false, true] {
                let mut quitting = Quitting::default();
                quitting.wish_for(wish(purpose.clone()));
                if is_now {
                    assert_eq!(quitting.go().as_ref(), Some(&purpose));
                } else {
                    assert_eq!(quitting.work_is_done(false), Done::Go(purpose.clone()));
                }
                let name = format!("{purpose:?} {is_shared}");
                assert_eq!(quitting.asked(is_shared, &works()), reply, "{name}");
            }
        }
    }

    #[test]
    fn a_dialog_of_the_app_is_waited_for() {
        let mut quitting = Quitting::default();
        let wish = Wish {
            purpose: Departure::Quit,
            agreed: vec!["id of vim".into()],
        };
        quitting.wish_for(wish.clone());
        assert_eq!(quitting.work_is_done(true), Done::InUse { is_new: true });
        let still = Done::InUse { is_new: false };
        assert_eq!(quitting.work_is_done(true), still, "a new host asks too");
        assert_eq!(quitting.look_at_use(true), Use::Goes);
        let ended = Use::Ended(wish);
        assert_eq!(quitting.look_at_use(false), ended);
        assert_eq!(quitting.work_is_done(true), Done::InUse { is_new: true });
        quitting.forget_wish();
        assert_eq!(quitting.look_at_use(true), Use::Moot);
    }

    #[test]
    fn a_second_question_leaves_the_wish_unless_it_is_answered_otherwise() {
        let mut quitting = Quitting::default();
        quitting.wish_for(wish(Departure::Update));
        assert_eq!(quitting.asked(false, &works()), Reply::Ask);
        assert_eq!(quitting.work_is_done(false), Done::Nothing, "it is open");
        assert_eq!(quitting.answered(Answer::Cancel), Reply::Stay);
        assert_eq!(quitting.wish, Some(wish(Departure::Update)));
        quitting.asked(false, &works());
        assert_eq!(
            quitting.answered(Answer::WhenDone),
            Reply::Depart(wish(Departure::Quit))
        );
        quitting.forget_wish();
        assert_eq!(
            quitting.work_is_done(false),
            Done::Nothing,
            "it crossed that"
        );
        assert_eq!(
            quitting.asked(false, &works()),
            Reply::Ask,
            "nothing was agreed to"
        );
    }

    #[test]
    fn a_question_within_a_question_quits_only_if_the_user_said_so() {
        let mut quitting = asking();
        assert_eq!(quitting.asked(false, &works()), Reply::Ask);
        assert_eq!(quitting.answered(Answer::Cancel), Reply::Stay);
        assert_eq!(quitting.answered(Answer::Cancel), Reply::Stay);
    }

    #[test]
    fn a_host_that_is_stopped_elsewhere_goes_before_all() {
        let mut quitting = asking();
        assert!(quitting.host_stopped());
        assert_eq!(quitting.answered(Answer::WhenDone), Reply::Quit);
        assert!(quitting.is_leaving() && !quitting.host_stopped());

        let mut quitting = Quitting::default();
        quitting.wish_for(wish(Departure::Quit));
        assert!(quitting.host_stopped());
        assert_eq!(quitting.work_is_done(false), Done::Nothing);
    }

    #[test]
    fn a_new_host_hears_of_the_wish() {
        let mut quitting = Quitting::default();
        assert_eq!(quitting.welcomed(), Greeting::Go(None));
        quitting.wish_for(wish(Departure::Quit));
        assert_eq!(
            quitting.welcomed(),
            Greeting::Go(Some(wish(Departure::Quit)))
        );
        assert_eq!(quitting.asked(true, &works()), Reply::Part);
        assert_eq!(quitting.welcomed(), Greeting::Part);
        assert_eq!(quitting.wish, None, "the host goes on");
    }

    #[test]
    fn esc_cancels_and_only_the_button_stops_the_work() {
        for (at, choice) in choices("Later".into(), "Now".into()).iter().enumerate() {
            let expected = match choice {
                Choice::Safe(_) => Answer::WhenDone,
                Choice::Cancel(_) => Answer::Cancel,
                Choice::Destructive(_) => Answer::Now,
            };
            assert_eq!(chosen(at), expected);
        }
    }

    #[test]
    fn the_question_says_what_goes_on() {
        assert_eq!(lines(&Work::default(), &Departure::Quit), [""; 0]);
        let work = Work {
            agents: 2,
            waiting: 1,
            runs: vec!["Test".into(), "Build".into()],
            stays: vec!["Server".into()],
            shells: vec![vec![program("vim"), program("node")]],
            has_others: true,
            booked: 1,
            is_unsaved: false,
        };
        let of_update = lines(&work, &Departure::Update);
        let lines = lines(&work, &Departure::Quit);
        assert_eq!(lines.len(), 7, "{lines:?}");
        assert!(lines[5].contains("vim, node"));
        assert!(lines[2].contains("Test, Build"));
        assert_eq!(lines[4], tr!("dialog-quit-stays", names = "Server"));
        assert_eq!(of_update[4], tr!("update-stays", names = "Server"));
    }

    #[test]
    fn the_question_says_that_only_updating_now_stops_the_work() {
        let mut work = Work {
            agents: 1,
            ..Work::default()
        };
        assert!(question(&work, &Departure::Update).ends_with(&tr!("update-message")));
        work.is_unsaved = true;
        assert!(question(&work, &Departure::Update).ends_with(&tr!("update-message-unsaved")));
    }

    #[test]
    fn asked_again_after_the_work_it_does_not_speak_of_work() {
        let mut work = Work::default();
        assert_eq!(question(&work, &Departure::Update), "");
        work.is_unsaved = true;
        assert_eq!(
            question(&work, &Departure::Update),
            tr!("update-unsaved-message")
        );
    }
}

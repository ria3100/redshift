// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which of the agent's questions a key is about, and what becomes of an answer when the user takes a
//! choice or writes. What they filled in is in the [`Drafts`]. Also what the menu has of it.

use redshift_protocol::contract::{
    Action, Asker, Field, InquiryKey, InquiryState, QuestionAnswer, QuestionSpot, Writing,
    WrittenAnswer,
};
use serde::Deserialize;

use crate::drafts::Drafts;

/// How many characters of a question or a choice a menu has.
const MENU_TEXT: usize = 60;

/// The part of an `InquiryItem` that this is about.
#[derive(Debug, Clone, Deserialize)]
pub struct Inquiry {
    pub(crate) id: String,
    pub(crate) asker: Option<Asker>,
    questions: Vec<Question>,
}

#[derive(Debug, Clone, Deserialize)]
struct Question {
    text: String,
    choices: Vec<Choice>,
    multiple: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Choice {
    label: String,
}

impl Inquiry {
    fn key(&self) -> InquiryKey {
        InquiryKey {
            errand: self.asker.as_ref().map(|asker| asker.errand.clone()),
            inquiry: self.id.clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn new(id: &str, asker: Option<Asker>, questions: &[(usize, bool)]) -> Self {
        let question = |&(choices, multiple): &(usize, bool)| Question {
            text: format!("{id}?"),
            choices: (1..=choices)
                .map(|number| Choice {
                    label: number.to_string(),
                })
                .collect(),
            multiple,
        };
        Self {
            id: id.into(),
            asker,
            questions: questions.iter().map(question).collect(),
        }
    }
}

/// Those that wait in the selected session.
#[derive(Default)]
pub struct Questions {
    session: Option<String>,
    inquiries: Vec<Inquiry>,
    /// The one in which the keyboard is.
    focused: Option<QuestionSpot>,
    /// The one that the user went to, until they answer it or the keyboard comes to one.
    turned: Option<QuestionSpot>,
    /// The one that the user answered last.
    last: Option<QuestionSpot>,
}

impl Questions {
    pub fn show(&mut self, session: Option<&str>, inquiries: Vec<Inquiry>) {
        if self.session.as_deref() != session {
            (self.focused, self.turned, self.last) = (None, None, None);
            self.session = session.map(str::to_owned);
        }
        self.inquiries = inquiries;
        for spot in [&mut self.focused, &mut self.turned, &mut self.last] {
            spot.take_if(|spot| question(&self.inquiries, spot).is_none());
        }
    }

    pub fn focus(&mut self, session: &str, spot: QuestionSpot, on: bool) {
        if !on {
            self.focused.take_if(|focused| *focused == spot);
        } else if self.is_there(session, &spot) {
            self.focused = Some(spot);
            self.turned = None;
        }
    }

    /// Goes to the question after the one that the keys are about, or before it, round again.
    pub fn turn(&mut self, session: &str, forward: bool, drafts: &Drafts) {
        if self.session.as_deref() != Some(session) {
            return;
        }
        let current = self.current(drafts);
        let mut all = self.spots();
        let Some(at) = all.iter().position(|spot| Some(spot) == current.as_ref()) else {
            return;
        };
        let step = if forward { 1 } else { all.len() - 1 };
        let next = (at + step) % all.len();
        self.focused = None;
        self.turned = Some(all.swap_remove(next));
    }

    fn spots(&self) -> Vec<QuestionSpot> {
        let of = |inquiry: &Inquiry| {
            let (of, count) = (inquiry.key(), inquiry.questions.len());
            let spots = (0..).take(count).map(move |question| QuestionSpot {
                of: of.clone(),
                question,
            });
            spots.collect::<Vec<_>>()
        };
        self.inquiries.iter().flat_map(of).collect()
    }

    fn is_there(&self, session: &str, spot: &QuestionSpot) -> bool {
        self.session.as_deref() == Some(session) && question(&self.inquiries, spot).is_some()
    }

    /// What the user filled in, one for each question, without choices that there are not.
    fn answers(&self, inquiry: &Inquiry, drafts: &Drafts) -> Vec<WrittenAnswer> {
        let InquiryKey {
            errand,
            inquiry: id,
        } = inquiry.key();
        let field = Field::Answers {
            errand,
            inquiry: id,
        };
        let session = self.session.clone().unwrap_or_default();
        let written = match drafts.written(&(session, field)) {
            Some(Writing::Answers { answers, .. }) => answers.as_slice(),
            _ => &[],
        };
        let questions = inquiry.questions.iter().enumerate();
        questions
            .map(|(index, question)| {
                let mut answer = written.get(index).cloned().unwrap_or_default();
                let count = question.choices.len();
                answer.choices.retain(|choice| (*choice as usize) < count);
                answer
            })
            .collect()
    }

    /// The one that a key with a number is about: where the keyboard is or the user went, or else the
    /// next without an answer. One with several choices to take stays until another is answered.
    fn current(&self, drafts: &Drafts) -> Option<QuestionSpot> {
        if let Some(spot) = self.focused.as_ref().or(self.turned.as_ref()) {
            return Some(spot.clone());
        }
        let mut all = Vec::new();
        for inquiry in &self.inquiries {
            let key = inquiry.key();
            let answers = self.answers(inquiry, drafts);
            for ((question, answer), index) in inquiry.questions.iter().zip(answers).zip(0..) {
                let spot = QuestionSpot {
                    of: key.clone(),
                    question: index,
                };
                all.push((spot, question.multiple, is_answer(&answer)));
            }
        }
        let last = all
            .iter()
            .position(|(spot, ..)| Some(spot) == self.last.as_ref());
        if let Some(last) = last
            && all[last].1
        {
            return self.last.clone();
        }
        let (before, after) = all.split_at(last.unwrap_or(0));
        let mut next = after.iter().chain(before);
        let open = next.find(|(.., is_answered)| !is_answered);
        open.or_else(|| all.get(last.unwrap_or(0)))
            .map(|(spot, ..)| spot.clone())
    }

    /// The user pressed the key with `number`, which counts from 1. Returns what is filled in then.
    pub fn pick(&mut self, session: &str, number: u32, drafts: &Drafts) -> Option<Writing> {
        let spot = self.current(drafts)?;
        self.take(session, spot, number.checked_sub(1)?, drafts)
    }

    /// The user took a choice, or took it back where there can be several.
    pub fn take(
        &mut self,
        session: &str,
        spot: QuestionSpot,
        choice: u32,
        drafts: &Drafts,
    ) -> Option<Writing> {
        self.fill_in(session, spot, drafts, |question, answer| {
            if choice as usize >= question.choices.len() {
                return false;
            }
            if !question.multiple {
                answer.choices = vec![choice];
                answer.uses_own = false;
            } else if answer.choices.contains(&choice) {
                answer.choices.retain(|taken| *taken != choice);
            } else {
                answer.choices.push(choice);
                answer.choices.sort_unstable();
            }
            true
        })
    }

    /// The user wrote an answer of their own.
    pub fn write(
        &mut self,
        session: &str,
        spot: QuestionSpot,
        own: String,
        drafts: &Drafts,
    ) -> Option<Writing> {
        self.fill_in(session, spot, drafts, |question, answer| {
            answer.uses_own = !own.is_empty();
            if answer.uses_own && !question.multiple {
                answer.choices.clear();
            }
            answer.own = own;
            true
        })
    }

    /// `change` returns whether it changed the answer.
    fn fill_in(
        &mut self,
        session: &str,
        spot: QuestionSpot,
        drafts: &Drafts,
        change: impl FnOnce(&Question, &mut WrittenAnswer) -> bool,
    ) -> Option<Writing> {
        if !self.is_there(session, &spot) {
            return None;
        }
        let inquiry = self.inquiries.iter().find(|it| it.key() == spot.of)?;
        let mut answers = self.answers(inquiry, drafts);
        let index = spot.question as usize;
        if !change(inquiry.questions.get(index)?, answers.get_mut(index)?) {
            return None;
        }
        let InquiryKey { errand, inquiry } = spot.of.clone();
        self.turned = None;
        self.last = Some(spot);
        Some(Writing::Answers {
            errand,
            inquiry,
            answers,
        })
    }

    /// What answers the inquiry, or all that wait. Empty if a question of these has no answer yet.
    pub fn submit(&self, session: &str, of: Option<&InquiryKey>, drafts: &Drafts) -> Vec<Action> {
        if self.session.as_deref() != Some(session) {
            return Vec::new();
        }
        let wanted = self.inquiries.iter();
        let wanted = wanted.filter(|inquiry| of.is_none_or(|of| *of == inquiry.key()));
        let answers = wanted.map(|inquiry| {
            let answers = self.answers(inquiry, drafts);
            let InquiryKey { errand, inquiry } = inquiry.key();
            answers
                .iter()
                .all(is_answer)
                .then(|| Action::AnswerQuestions {
                    session: session.to_owned(),
                    errand,
                    inquiry,
                    answers: Some(answers.into_iter().map(given).collect()),
                })
        });
        answers.collect::<Option<_>>().unwrap_or_default()
    }

    /// How each is filled in, and the one that a key with a number is about.
    pub fn state(&self, drafts: &Drafts) -> (Vec<InquiryState>, Option<QuestionSpot>) {
        let inquiries = self.inquiries.iter().map(|inquiry| {
            let answers = self.answers(inquiry, drafts);
            InquiryState {
                of: inquiry.key(),
                is_complete: answers.iter().all(is_answer),
                answers,
            }
        });
        (inquiries.collect(), self.current(drafts))
    }
}

/// The questions and what is filled in, for the menu. What it is asked about is of the time when the menu
/// opened, and may be gone.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub questions: &'a Questions,
    pub drafts: &'a Drafts,
}

/// The question that the keys are about.
pub struct Current {
    pub session: String,
    pub spot: QuestionSpot,
    pub text: String,
    pub choices: Vec<String>,
}

impl Asked<'_> {
    pub fn current(self) -> Option<Current> {
        let spot = self.questions.current(self.drafts)?;
        let question = question(&self.questions.inquiries, &spot)?;
        let choices = question.choices.iter();
        Some(Current {
            session: self.questions.session.clone()?,
            text: brief(&question.text),
            choices: choices.map(|choice| brief(&choice.label)).collect(),
            spot,
        })
    }

    pub fn has_several(self, session: &str) -> bool {
        self.questions.session.as_deref() == Some(session) && self.questions.spots().len() > 1
    }

    fn answers(self, session: &str, of: &InquiryKey) -> Option<Vec<WrittenAnswer>> {
        let is_shown = self.questions.session.as_deref() == Some(session);
        let mut inquiries = self.questions.inquiries.iter().filter(|_| is_shown);
        let inquiry = inquiries.find(|inquiry| inquiry.key() == *of)?;
        Some(self.questions.answers(inquiry, self.drafts))
    }

    pub fn is_there(self, session: &str, of: &InquiryKey) -> bool {
        self.answers(session, of).is_some()
    }

    pub fn is_complete(self, session: &str, of: &InquiryKey) -> bool {
        let answers = self.answers(session, of);
        answers.is_some_and(|answers| answers.iter().all(is_answer))
    }

    pub fn is_taken(self, session: &str, spot: &QuestionSpot, choice: u32) -> bool {
        let answers = self.answers(session, &spot.of).unwrap_or_default();
        let answer = answers.get(spot.question as usize);
        answer.is_some_and(|answer| answer.choices.contains(&choice))
    }
}

/// In one line, and cut.
fn brief(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= MENU_TEXT {
        return text;
    }
    let cut: String = text.chars().take(MENU_TEXT - 1).collect();
    format!("{cut}…")
}

fn question<'a>(inquiries: &'a [Inquiry], spot: &QuestionSpot) -> Option<&'a Question> {
    let inquiry = inquiries.iter().find(|inquiry| inquiry.key() == spot.of)?;
    inquiry.questions.get(spot.question as usize)
}

fn own(answer: &WrittenAnswer) -> &str {
    if answer.uses_own {
        answer.own.trim()
    } else {
        ""
    }
}

fn is_answer(answer: &WrittenAnswer) -> bool {
    !answer.choices.is_empty() || !own(answer).is_empty()
}

fn given(answer: WrittenAnswer) -> QuestionAnswer {
    QuestionAnswer {
        own: own(&answer).to_owned(),
        choices: answer.choices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a screen has of questions in a session "s".
    struct Trial {
        questions: Questions,
        drafts: Drafts,
    }

    impl Trial {
        fn new(inquiries: Vec<Inquiry>) -> Self {
            let mut questions = Questions::default();
            questions.show(Some("s"), inquiries);
            Self {
                questions,
                drafts: Drafts::default(),
            }
        }

        /// One inquiry with a question for each: how many choices, and whether several can be taken.
        fn of(questions: &[(usize, bool)]) -> Self {
            Self::new(vec![Inquiry::new("q", None, questions)])
        }

        fn keep(&mut self, writing: Option<Writing>) -> bool {
            let is_changed = writing.is_some();
            if let Some(writing) = writing {
                self.drafts.write("s", writing);
            }
            is_changed
        }

        fn pick(&mut self, number: u32) -> bool {
            let writing = self.questions.pick("s", number, &self.drafts);
            self.keep(writing)
        }

        fn write(&mut self, at: u32, own: &str) {
            let writing = self
                .questions
                .write("s", spot("q", at), own.into(), &self.drafts);
            assert!(self.keep(writing));
        }

        /// What the keys are about, as "q/0" for the first question.
        fn at(&self) -> String {
            let spot = self.questions.state(&self.drafts).1;
            spot.map_or_else(String::new, |spot| {
                format!("{}/{}", spot.of.inquiry, spot.question)
            })
        }

        fn taken(&self) -> Vec<Vec<u32>> {
            let inquiries = self.questions.state(&self.drafts).0.into_iter();
            let answers = inquiries.flat_map(|inquiry| inquiry.answers);
            answers.map(|answer| answer.choices).collect()
        }

        fn submitted(&self) -> usize {
            self.questions.submit("s", None, &self.drafts).len()
        }
    }

    fn spot(inquiry: &str, question: u32) -> QuestionSpot {
        QuestionSpot {
            of: InquiryKey {
                errand: None,
                inquiry: inquiry.into(),
            },
            question,
        }
    }

    #[test]
    fn a_number_goes_from_question_to_question() {
        let mut trial = Trial::of(&[(2, false), (3, false)]);
        assert_eq!(trial.at(), "q/0");
        assert!(trial.pick(2));
        assert_eq!(trial.at(), "q/1");
        assert!(!trial.pick(4) && !trial.pick(0), "there is no such choice");
        assert_eq!(trial.submitted(), 0, "one is open");
        assert!(trial.pick(3));
        assert_eq!(trial.taken(), [[1], [2]]);
        assert_eq!(trial.at(), "q/1", "it can be put right");
        assert!(trial.pick(1));
        assert_eq!(trial.taken(), [[1], [0]]);
        assert_eq!(trial.submitted(), 1);
    }

    #[test]
    fn a_question_with_several_choices_keeps_the_numbers() {
        let mut trial = Trial::of(&[(3, true), (2, false)]);
        assert!(trial.pick(3) && trial.pick(1));
        assert_eq!(trial.taken(), [vec![0, 2], vec![]]);
        assert!(trial.pick(3), "takes it back");
        assert_eq!(trial.taken(), [vec![0], vec![]]);
        let writing = trial.questions.take("s", spot("q", 1), 0, &trial.drafts);
        trial.keep(writing);
        assert_eq!(trial.at(), "q/1", "the user went there");
    }

    #[test]
    fn the_keyboard_says_which_question_it_is() {
        let mut trial = Trial::of(&[(2, false), (2, false)]);
        trial.questions.focus("s", spot("q", 1), true);
        trial.questions.focus("s", spot("q", 0), false);
        assert!(trial.pick(1) && trial.pick(2));
        assert_eq!(trial.taken(), [vec![], vec![1]]);
        trial.questions.focus("s", spot("q", 1), false);
        assert_eq!(trial.at(), "q/0", "the one that is open");
        trial.questions.focus("other", spot("q", 1), true);
        trial.questions.focus("s", spot("q", 2), true);
        assert_eq!(trial.at(), "q/0");
    }

    #[test]
    fn own_words_take_the_place_of_one_choice_and_join_several() {
        let mut trial = Trial::of(&[(2, false), (2, true)]);
        trial.pick(1);
        trial.write(0, "neither");
        trial.pick(2);
        trial.write(1, "and this");
        assert_eq!(trial.taken(), [vec![], vec![1]]);
        let answers = trial.questions.submit("s", None, &trial.drafts).remove(0);
        let Action::AnswerQuestions {
            answers: Some(answers),
            ..
        } = answers
        else {
            panic!("{answers:?}");
        };
        let own: Vec<_> = answers.iter().map(|answer| answer.own.as_str()).collect();
        assert_eq!(own, ["neither", "and this"]);
        trial.write(0, "  ");
        assert_eq!(trial.submitted(), 0, "that says nothing");
        let writing = trial.questions.take("s", spot("q", 0), 0, &trial.drafts);
        trial.keep(writing);
        let state = trial.questions.state(&trial.drafts).0.remove(0);
        let first = &state.answers[0];
        assert!(
            !first.uses_own && first.own == "  ",
            "it stays in its field"
        );
    }

    #[test]
    fn two_agents_are_answered_one_after_the_other() {
        let asker = Asker {
            errand: "e".into(),
            name: "Bot".into(),
            is_worker: false,
        };
        let of_bot = Inquiry::new("r", Some(asker), &[(2, false)]);
        let mut trial = Trial::new(vec![Inquiry::new("q", None, &[(2, false)]), of_bot]);
        assert!(trial.pick(1));
        assert_eq!(trial.at(), "r/0");
        let own = spot("q", 0).of;
        let submit = |trial: &Trial, of| trial.questions.submit("s", of, &trial.drafts).len();
        assert_eq!((submit(&trial, None), submit(&trial, Some(&own))), (0, 1));
        assert!(trial.pick(2));
        assert_eq!(submit(&trial, None), 2);
        let other = trial.questions.submit("other", None, &trial.drafts);
        assert_eq!(other, []);
    }

    #[test]
    fn nothing_is_taken_from_what_went_away() {
        let mut trial = Trial::of(&[(2, false)]);
        trial.questions.focus("s", spot("q", 0), true);
        trial
            .questions
            .show(Some("s"), vec![Inquiry::new("r", None, &[(1, false)])]);
        assert_eq!(trial.at(), "r/0");
        let gone = trial.questions.take("s", spot("q", 0), 0, &trial.drafts);
        assert!(!trial.keep(gone));
        trial.questions.show(Some("s"), Vec::new());
        assert!(!trial.pick(1));
        assert_eq!(trial.submitted(), 0);
    }

    #[test]
    fn a_choice_that_there_is_not_is_no_answer() {
        let mut trial = Trial::of(&[(1, false)]);
        trial.keep(Some(Writing::Answers {
            errand: None,
            inquiry: "q".into(),
            answers: vec![WrittenAnswer {
                choices: vec![4],
                ..WrittenAnswer::default()
            }],
        }));
        assert_eq!(trial.submitted(), 0);
    }

    #[test]
    fn the_user_goes_from_question_to_question() {
        let of_bot = Inquiry::new("r", None, &[(1, false)]);
        let mut trial = Trial::new(vec![
            Inquiry::new("q", None, &[(2, false), (2, true)]),
            of_bot,
        ]);
        let turn = |trial: &mut Trial, forward| {
            trial.questions.turn("s", forward, &trial.drafts);
            trial.at()
        };
        assert_eq!(turn(&mut trial, true), "q/1");
        assert_eq!(turn(&mut trial, true), "r/0");
        assert_eq!(turn(&mut trial, true), "q/0", "round again");
        assert_eq!(turn(&mut trial, false), "r/0");
        assert!(trial.pick(1));
        assert_eq!(trial.at(), "q/0", "the next without an answer");

        trial.questions.focus("s", spot("q", 0), true);
        assert_eq!(turn(&mut trial, true), "q/1", "away from the keyboard");
        trial.questions.focus("s", spot("q", 0), false);
        assert_eq!(trial.at(), "q/1", "which left the other after that");
        trial.questions.focus("s", spot("q", 1), true);
        trial.questions.focus("s", spot("q", 1), false);
        assert_eq!(trial.at(), "q/0", "back to the message");

        trial.questions.turn("other", true, &trial.drafts);
        assert_eq!(trial.at(), "q/0");
    }

    #[test]
    fn a_menu_has_a_text_in_one_line_and_cut() {
        assert_eq!(brief(" a\n\tb "), "a b");
        let long = brief(&"あ".repeat(MENU_TEXT + 1));
        assert_eq!(long.chars().count(), MENU_TEXT);
        assert!(long.ends_with("あ…"));
        assert_eq!(brief(&long), long);
    }
}

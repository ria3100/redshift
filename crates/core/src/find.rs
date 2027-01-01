// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Finds a text in what the user and the agent said, as it reads on the screen: without the marks
//! of Markdown, and only within a paragraph, a cell of a table or a block of code. [`crate::fold`] says which
//! texts are the same.

use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::fold::Folded;
use crate::text::visible;

/// One of the places where the text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub row: u32,
    /// Counts those in the row, from 0.
    pub nth: u32,
}

/// What a row says.
#[derive(Debug, Clone)]
pub enum Said<'a> {
    /// Texts that show apart from each other, in their order.
    Plain(Vec<&'a str>),
    Markdown(&'a str),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    pub total: u32,
    /// Counts all from 1, and where the user is among them. `None` if there are none.
    pub at: Option<(u32, Place)>,
}

/// A row as it was last looked through.
#[derive(Debug)]
struct Known {
    said: Vec<String>,
    /// What it reads as.
    blocks: Vec<Folded>,
    count: u32,
}

/// The rows that have the text, and where the user is among the places.
#[derive(Debug, Default)]
pub struct Places {
    /// In the order of the rows, with how often each has it.
    counts: Vec<(u32, u32)>,
    at: Option<Place>,
}

impl Places {
    /// The row `row`, which is after all others, has the text `count` times.
    pub fn add(&mut self, row: u32, count: u32) {
        if count > 0 {
            self.counts.push((row, count));
        }
    }

    /// The same for one that is before all others.
    pub fn add_first(&mut self, row: u32, count: u32) {
        if count > 0 {
            self.counts.insert(0, (row, count));
        }
    }

    /// Only these rows are still there as they were. The user stays where they are.
    pub fn keep(&mut self, rows: Range<u32>) {
        self.counts.retain(|(row, _)| rows.contains(row));
    }

    /// Goes to the next one, or the one before, and round at the end.
    pub fn go(&mut self, forward: bool) {
        let Some(at) = self.at else {
            return;
        };
        let last = |&(row, count): &(u32, u32)| Place {
            row,
            nth: count - 1,
        };
        let first = |&(row, _): &(u32, u32)| Place { row, nth: 0 };
        let mut counts = self.counts.iter();
        self.at = if forward {
            let here = counts.clone().find(|(row, _)| *row == at.row);
            if here.is_some_and(|(_, count)| at.nth + 1 < *count) {
                Some(Place {
                    nth: at.nth + 1,
                    ..at
                })
            } else {
                let next = counts.find(|(row, _)| *row > at.row);
                next.or(self.counts.first()).map(first)
            }
        } else if at.nth > 0 {
            Some(Place {
                nth: at.nth - 1,
                ..at
            })
        } else {
            let before = counts.rfind(|(row, _)| *row < at.row);
            before.or(self.counts.last()).map(last)
        };
    }

    /// The user is at `from`, or at the last place before it, else at the first after it.
    pub fn settle(&mut self, from: Place) {
        self.at = self.nearest(from);
    }

    pub fn found(&self) -> Found {
        Found {
            total: self.counts.iter().map(|(_, count)| count).sum(),
            at: self.at.map(|at| (self.number(at), at)),
        }
    }

    /// `from` or the last one before it, else the first one after it.
    fn nearest(&self, from: Place) -> Option<Place> {
        let mut counts = self.counts.iter();
        let above = counts.rfind(|(row, _)| *row <= from.row);
        if let Some(&(row, count)) = above {
            let nth = if row == from.row {
                from.nth.min(count - 1)
            } else {
                count - 1
            };
            return Some(Place { row, nth });
        }
        let &(row, _) = self.counts.first()?;
        Some(Place { row, nth: 0 })
    }

    fn number(&self, at: Place) -> u32 {
        let before = self.counts.iter().take_while(|(row, _)| *row < at.row);
        before.map(|(_, count)| count).sum::<u32>() + at.nth + 1
    }
}

/// The search in one conversation.
#[derive(Debug, Default)]
pub struct Search {
    text: String,
    needle: Folded,
    /// The last row that the user saw as they began.
    near: u32,
    places: Places,
    known: HashMap<u32, Known>,
}

impl Search {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Looks for `text` from now on, upwards from the row `near`. Another search for the same stays
    /// where it is.
    pub fn look_for(&mut self, text: String, near: u32) {
        if text == self.text {
            return;
        }
        self.needle = Folded::new(&text);
        self.text = text;
        self.near = near;
        self.places = Places::default();
        for known in self.known.values_mut() {
            known.count = count(&known.blocks, &self.needle);
        }
    }

    /// Goes to the next one, or the one before, and round at the end.
    pub fn go(&mut self, forward: bool) {
        self.places.go(forward);
    }

    /// Looks through the rows, which are in their order. Where the user is stays as long as that is
    /// there.
    pub fn look<'a>(&mut self, rows: impl Iterator<Item = (u32, Said<'a>)>) -> Found {
        let mut before = std::mem::take(&mut self.known);
        self.places.keep(0..0);
        for (row, said) in rows {
            let texts = match &said {
                Said::Plain(texts) => &texts[..],
                Said::Markdown(text) => std::slice::from_ref(text),
            };
            let known = before
                .remove(&row)
                .filter(|known| known.said == texts)
                .unwrap_or_else(|| {
                    let blocks: Vec<_> = match &said {
                        Said::Plain(texts) => texts.iter().map(|it| Folded::new(it)).collect(),
                        Said::Markdown(text) => {
                            blocks(text).iter().map(|it| Folded::new(it)).collect()
                        }
                    };
                    Known {
                        said: texts.iter().map(|it| (*it).to_owned()).collect(),
                        count: count(&blocks, &self.needle),
                        blocks,
                    }
                });
            self.places.add(row, known.count);
            self.known.insert(row, known);
        }
        let from = self.places.at.unwrap_or(Place {
            row: self.near,
            nth: u32::MAX,
        });
        self.places.settle(from);
        self.places.found()
    }
}

fn count(blocks: &[Folded], needle: &Folded) -> u32 {
    let count: usize = (blocks.iter())
        .map(|block| block.places(needle).count())
        .sum();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// What each paragraph, heading, cell of a table and block of code of a Markdown text reads as.
/// Outside of blocks of code, characters that would not show read as their codes.
pub fn blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut block = String::new();
    let mut end = |block: &mut String| {
        if !block.is_empty() {
            blocks.push(std::mem::take(block));
        }
    };
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut in_code = false;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Text(text) if in_code => block.push_str(&text),
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) | Event::Html(text) => {
                block.push_str(&visible(&text));
            }
            Event::SoftBreak => block.push(' '),
            Event::HardBreak => block.push('\n'),
            Event::Start(tag) if !is_inline(&tag) => {
                in_code = matches!(tag, Tag::CodeBlock(_));
                end(&mut block);
            }
            Event::End(tag) if !is_inline_end(tag) => {
                in_code = false;
                end(&mut block);
            }
            _ => {}
        }
    }
    end(&mut block);
    blocks
}

fn is_inline(tag: &Tag<'_>) -> bool {
    is_inline_end(tag.to_end())
}

fn is_inline_end(tag: TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(search: &mut Search, rows: &[(u32, &str)]) -> (u32, Option<(u32, u32, u32)>) {
        let said = rows.iter().map(|(row, text)| (*row, Said::Markdown(text)));
        let found = search.look(said);
        let at = found.at.map(|(number, at)| (number, at.row, at.nth));
        (found.total, at)
    }

    fn search(text: &str, near: u32) -> Search {
        let mut search = Search::default();
        search.look_for(text.into(), near);
        search
    }

    #[test]
    fn a_text_is_found_as_it_reads() {
        for (text, markdown, wanted) in [
            ("保存先", "**保存**先を変える", 1),
            ("SAVE", "`save` and *Save*", 2),
            ("example", "[here](https://example.com)", 0),
            ("here", "[here](https://example.com)", 1),
            ("let x", "```rust\nlet x = 1;\n```", 1),
            ("rust", "```rust\nlet x = 1;\n```", 0),
            ("one two", "one\ntwo", 1),
            ("one two", "one\n\ntwo", 0),
            ("ab", "|a|b|\n|-|-|\n|ab|b|", 1),
            ("aa", "aaaa", 2),
            ("*", "**a**", 0),
            ("202e", "a&#x202E;b\u{202E}", 2),
            ("202e", "```\na\u{202E}\n```", 0),
            ("", "a", 0),
        ] {
            let found = search(text, 0).look([(0, Said::Markdown(markdown))].into_iter());
            assert_eq!(found.total, wanted, "{text:?} in {markdown:?}");
        }
        let found = search("**a**", 0).look([(0, Said::Plain(vec!["**A**"]))].into_iter());
        assert_eq!(found.total, 1, "what the user said has no marks");
    }

    #[test]
    fn texts_of_one_row_are_looked_through_apart() {
        let mut search = search("ab", 9);
        let mut look = |texts: &[&str]| {
            let found = search.look([(3, Said::Plain(texts.to_vec()))].into_iter());
            (found.total, found.at.map(|(_, at)| at.nth))
        };
        assert_eq!(look(&["xa", "b ab", "ab ab"]), (3, Some(2)));
        assert_eq!(look(&["xab", " ab", "ab ab"]), (4, Some(2)), "they changed");
        assert_eq!(look(&["a", "b"]), (0, None));
    }

    const ROWS: [(u32, &str); 4] = [(1, "x"), (4, "x x"), (6, "-"), (9, "x")];

    #[test]
    fn it_begins_with_the_last_one_that_the_user_saw_or_scrolled_by() {
        for (near, wanted) in [
            (9, (4, 9, 0)),
            (8, (3, 4, 1)),
            (4, (3, 4, 1)),
            (3, (1, 1, 0)),
            (0, (1, 1, 0)),
        ] {
            let found = look(&mut search("x", near), &ROWS);
            assert_eq!(found, (4, Some(wanted)), "from {near}");
        }
        assert_eq!(look(&mut search("y", 9), &ROWS), (0, None));
    }

    #[test]
    fn it_goes_round() {
        let mut search = search("x", 0);
        look(&mut search, &ROWS);
        let mut seen = Vec::new();
        for forward in [true, true, true, true, false, false, false, false] {
            search.go(forward);
            seen.push(look(&mut search, &ROWS).1.map(|(number, ..)| number));
        }
        assert_eq!(seen, [2, 3, 4, 1, 4, 3, 2, 1].map(Some));
    }

    #[test]
    fn where_the_user_is_stays_while_the_conversation_goes_on() {
        let mut search = search("x", 9);
        search.look_for("x".into(), 9);
        look(&mut search, &ROWS);
        search.go(false);
        let more = [(1, "x"), (4, "x x"), (9, "x x"), (12, "x")];
        assert_eq!(look(&mut search, &more), (6, Some((3, 4, 1))));
        search.look_for("x".into(), 12);
        assert_eq!(look(&mut search, &more), (6, Some((3, 4, 1))), "the same");
        assert_eq!(
            look(&mut search, &[(1, "x"), (4, "x")]),
            (2, Some((2, 4, 0)))
        );
        assert_eq!(look(&mut search, &[(5, "x")]), (1, Some((1, 5, 0))));
        assert_eq!(look(&mut search, &[]), (0, None));
        search.go(true);
        search.look_for("x x".into(), 12);
        assert_eq!(look(&mut search, &more), (2, Some((2, 9, 0))));
    }
}

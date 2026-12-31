// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Finds a text in what the user and the agent said, as it reads on the screen: without the marks
//! of Markdown, and only within a paragraph, a cell of a table or a block of code. Upper and lower
//! case are the same.

use std::collections::HashMap;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// One of the places where the text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub row: u32,
    /// Counts those in the row, from 0.
    pub nth: u32,
}

/// What a row says.
#[derive(Debug, Clone, Copy)]
pub enum Said<'a> {
    Plain(&'a str),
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
    said: String,
    /// What it reads as, in lower case.
    blocks: Vec<String>,
    count: u32,
}

/// The search in one conversation.
#[derive(Debug, Default)]
pub struct Search {
    text: String,
    /// `text` in lower case.
    needle: String,
    /// The last row that the user saw as they began.
    near: u32,
    at: Option<Place>,
    known: HashMap<u32, Known>,
    /// The rows that have the text, in their order, and how often.
    counts: Vec<(u32, u32)>,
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
        self.needle = folded(&text);
        self.text = text;
        self.near = near;
        self.at = None;
        self.counts.clear();
        for known in self.known.values_mut() {
            known.count = count(&known.blocks, &self.needle);
        }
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

    /// Looks through the rows, which are in their order. Where the user is stays as long as that is
    /// there.
    pub fn look<'a>(&mut self, rows: impl Iterator<Item = (u32, Said<'a>)>) -> Found {
        let mut before = std::mem::take(&mut self.known);
        self.counts.clear();
        for (row, said) in rows {
            let (Said::Plain(text) | Said::Markdown(text)) = said;
            let known = before
                .remove(&row)
                .filter(|known| known.said == text)
                .unwrap_or_else(|| {
                    let mut blocks = match said {
                        Said::Plain(text) => vec![text.to_owned()],
                        Said::Markdown(text) => blocks(text),
                    };
                    for block in &mut blocks {
                        *block = folded(block);
                    }
                    Known {
                        said: text.to_owned(),
                        count: count(&blocks, &self.needle),
                        blocks,
                    }
                });
            if known.count > 0 {
                self.counts.push((row, known.count));
            }
            self.known.insert(row, known);
        }
        let from = self.at.unwrap_or(Place {
            row: self.near,
            nth: u32::MAX,
        });
        self.at = self.nearest(from);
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

fn folded(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

fn count(blocks: &[String], needle: &str) -> u32 {
    if needle.is_empty() {
        return 0;
    }
    let count: usize = (blocks.iter())
        .map(|block| block.matches(needle).count())
        .sum();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// What each paragraph, heading, cell of a table and block of code of a Markdown text reads as.
pub fn blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut block = String::new();
    let mut end = |block: &mut String| {
        if !block.is_empty() {
            blocks.push(std::mem::take(block));
        }
    };
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) | Event::Html(text) => {
                block.push_str(&text);
            }
            Event::SoftBreak => block.push(' '),
            Event::HardBreak => block.push('\n'),
            Event::Start(tag) if !is_inline(&tag) => end(&mut block),
            Event::End(tag) if !is_inline_end(tag) => end(&mut block),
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
            ("", "a", 0),
        ] {
            let found = search(text, 0).look([(0, Said::Markdown(markdown))].into_iter());
            assert_eq!(found.total, wanted, "{text:?} in {markdown:?}");
        }
        let found = search("**a**", 0).look([(0, Said::Plain("**A**"))].into_iter());
        assert_eq!(found.total, 1, "what the user said has no marks");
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

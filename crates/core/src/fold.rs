// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which texts are the same to one who looks for them, as in Safari: upper and lower case, full and
//! half width, Hiragana and Katakana, curly and straight quotes, and one character or a character
//! with a mark. A letter without an accent also finds those with one, but not the other way round.
//! か and が, or つ and っ, are different.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

/// A text without the differences that do not count.
#[derive(Debug, Default)]
pub struct Folded {
    text: String,
    /// The accents that `text` lacks, each with the place in `text` that it follows.
    accents: Vec<(usize, char)>,
}

impl Folded {
    pub fn new(text: &str) -> Self {
        Self::with(text, |_| {})
    }

    /// `each` gets the length of the folded text before each character.
    fn with(text: &str, mut each: impl FnMut(usize)) -> Self {
        let mut folded = Self {
            text: String::with_capacity(text.len()),
            accents: Vec::new(),
        };
        for character in text.chars() {
            each(folded.text.len());
            if character.is_ascii() {
                folded.text.push(character.to_ascii_lowercase());
            } else if is_whole(character) {
                folded.text.push(character);
            } else {
                PARTS.with_borrow_mut(|parts| {
                    let parts = parts
                        .entry(character)
                        .or_insert_with(|| parts_of(character));
                    parts.chars().for_each(|part| folded.push(part));
                });
            }
        }
        folded
    }

    fn push(&mut self, part: char) {
        let letter = self.text.chars().next_back();
        if is_accent(part) && letter.is_some_and(takes_accents) {
            self.accents.push((self.text.len(), part));
        } else {
            self.text.push(part);
        }
    }

    /// Where `wanted` is, without overlaps.
    pub fn places<'a>(&'a self, wanted: &'a Self) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut from = 0;
        std::iter::from_fn(move || {
            let first = wanted.text.chars().next()?;
            loop {
                let start = from + self.text.get(from..)?.find(&wanted.text)?;
                let end = start + wanted.text.len();
                let goes_on = self.text[end..].chars().next().is_some_and(continues);
                if !goes_on && self.has_accents(wanted, start) {
                    from = end;
                    return Some(start..end);
                }
                from = start + first.len_utf8();
            }
        })
    }

    fn has_accents(&self, wanted: &Self, start: usize) -> bool {
        (wanted.accents.chunk_by(|a, b| a.0 == b.0)).all(|accents| {
            let place = start + accents[0].0;
            let first = self.accents.partition_point(|(at, _)| *at < place);
            let here = self.accents[first..].iter();
            let here = here.take_while(|(at, _)| *at == place);
            here.map(|(_, accent)| accent)
                .eq(accents.iter().map(|(_, accent)| accent))
        })
    }
}

/// Where `wanted` is in `whole`, in UTF-16 units. There are as many as [`Folded::places`] has.
pub fn ranges(wanted: &str, whole: &str) -> Vec<Range<usize>> {
    ranges_in(wanted, whole, char::len_utf16)
}

/// The same in UTF-8.
pub fn byte_ranges(wanted: &str, whole: &str) -> Vec<Range<usize>> {
    ranges_in(wanted, whole, char::len_utf8)
}

fn ranges_in(wanted: &str, whole: &str, length: fn(char) -> usize) -> Vec<Range<usize>> {
    let mut starts = Vec::with_capacity(whole.len());
    let folded = Folded::with(whole, |start| starts.push(start));
    let mut units = Vec::with_capacity(starts.len() + 1);
    let mut unit = 0;
    units.push(unit);
    for character in whole.chars() {
        unit += length(character);
        units.push(unit);
    }
    let wanted = Folded::new(wanted);
    let places = folded.places(&wanted).map(|place| {
        let first = starts.partition_point(|start| *start <= place.start) - 1;
        // Accents that are characters of their own begin where the next letter does.
        let next = if place.end == folded.text.len() {
            starts.len()
        } else {
            starts.partition_point(|start| *start <= place.end) - 1
        };
        let end = next.max(starts.partition_point(|start| *start < place.end));
        units[first]..units[end]
    });
    places.collect()
}

thread_local! {
    /// What the characters that were met are made of.
    static PARTS: RefCell<HashMap<char, Box<str>>> = RefCell::default();
}

fn parts_of(character: char) -> Box<str> {
    let parts = redshift_os::decomposed(character);
    let mut folded = String::new();
    for part in parts.chars().flat_map(char::to_lowercase) {
        match part {
            'ß' => folded.push_str("ss"),
            'ς' => folded.push('σ'),
            '“' | '”' | '„' | '‟' | '«' | '»' => folded.push('"'),
            '‘' | '’' | '‚' | '‛' | '‹' | '›' => folded.push('\''),
            'ァ'..='ヶ' => folded.extend(char::from_u32(u32::from(part) - KATAKANA)),
            _ => folded.push(part),
        }
    }
    folded.into()
}

/// How far a Katakana is from its Hiragana.
const KATAKANA: u32 = 'ァ' as u32 - 'ぁ' as u32;

/// Chinese characters are the same as nothing else, but for those that are only there twice.
fn is_whole(character: char) -> bool {
    matches!(character, '\u{3400}'..='\u{9fff}')
}

fn is_accent(character: char) -> bool {
    matches!(character, '\u{300}'..='\u{36f}')
}

/// Of Latin and Greek letters. In other scripts a mark makes another letter, as in и and й.
fn takes_accents(letter: char) -> bool {
    letter < '\u{400}' && letter.is_alphabetic()
}

/// Belongs to the character before it: a mark, or the rest of a Korean syllable.
fn continues(character: char) -> bool {
    is_accent(character) || matches!(character, '\u{3099}' | '\u{309a}' | '\u{1160}'..='\u{11ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finds(wanted: &str, whole: &str) -> usize {
        let count = Folded::new(whole).places(&Folded::new(wanted)).count();
        let ranges = ranges(wanted, whole);
        assert_eq!(ranges.len(), count, "{wanted:?} in {whole:?}");
        count
    }

    #[test]
    fn what_reads_alike_is_the_same() {
        for (a, b) in [
            ("save", "SAVE"),
            ("ABC１", "ａｂｃ1"),
            ("カタカナ", "ｶﾀｶﾅ"),
            ("ガパ", "ｶﾞﾊﾟ"),
            ("ひらがな", "ヒラガナ"),
            ("ヴ", "ゔ"),
            ("が", "か\u{3099}"),
            ("café", "cafe\u{301}"),
            ("각", "\u{1100}\u{1161}\u{11a8}"),
            ("神", "\u{fa19}"),
            ("ー（。）", "ｰ(｡)"),
            ("ß", "SS"),
            ("Σ", "ς"),
            ("ﬁ", "fi"),
            ("①", "1"),
            ("\"it's\"", "“it’s”"),
            ("a b", "a\u{3000}b"),
            ("a b", "a\u{a0}b"),
        ] {
            assert_eq!(finds(a, b), 1, "{a:?} in {b:?}");
            assert_eq!(finds(b, a), 1, "{b:?} in {a:?}");
        }
    }

    #[test]
    fn what_reads_otherwise_is_not() {
        for (a, b) in [
            ("か", "が"),
            ("は", "ぱ"),
            ("カ", "ｶﾞ"),
            ("か", "か\u{3099}"),
            ("つ", "っ"),
            ("や", "ゃ"),
            ("и", "й"),
            ("가", "각"),
            ("é", "ê"),
            ("-", "—"),
        ] {
            assert_eq!(finds(a, b), 0, "{a:?} in {b:?}");
            assert_eq!(finds(b, a), 0, "{b:?} in {a:?}");
        }
        assert_eq!(finds("か", "がか"), 1);
        assert_eq!(finds("", "a"), 0);
    }

    #[test]
    fn a_letter_without_an_accent_finds_those_with_one() {
        assert_eq!(finds("resume", "résumé resume\u{301}"), 2);
        assert_eq!(finds("résume", "résumé resumé"), 1);
        assert_eq!(finds("é", "e"), 0);
        assert_eq!(finds("ά", "α"), 0);
        assert_eq!(finds("α", "ά"), 1);
    }

    #[test]
    fn a_range_has_whole_characters() {
        let cases: [(_, _, &[(usize, usize)]); 8] = [
            ("b", "a😀b", &[(3, 4)]),
            ("が", "x\u{ff76}\u{ff9e}y", &[(1, 3)]),
            ("e", "xe\u{301}y", &[(1, 3)]),
            ("y", "xe\u{301}y", &[(3, 4)]),
            ("é", "e\u{301}", &[(0, 2)]),
            ("株式", "a㍿b", &[(1, 2)]),
            ("aa", "aaaa", &[(0, 2), (2, 4)]),
            (".", "…", &[(0, 1), (0, 1), (0, 1)]),
        ];
        for (wanted, whole, found) in cases {
            let ranges = ranges(wanted, whole);
            let ranges: Vec<_> = ranges.iter().map(|it| (it.start, it.end)).collect();
            assert_eq!(ranges, found, "{wanted:?} in {whole:?}");
        }
    }
}

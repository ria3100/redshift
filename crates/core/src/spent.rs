// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How many tokens a request takes, with all its turns, subagents, workers and bots.

use std::ops::Add;

use serde::{Deserialize, Serialize};

/// Each token is in one of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub cache_written: u64,
    pub cache_read: u64,
    /// With what the model thought.
    pub output: u64,
}

impl Tokens {
    /// All but what was read from the cache, which is the whole conversation again for each call of
    /// the model.
    pub fn fresh(&self) -> u64 {
        self.input + self.cache_written + self.output
    }

    /// What was added since `before`. `None` if this is no later count of the same.
    pub fn since(&self, before: &Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(before.input)?,
            cache_written: self.cache_written.checked_sub(before.cache_written)?,
            cache_read: self.cache_read.checked_sub(before.cache_read)?,
            output: self.output.checked_sub(before.output)?,
        })
    }
}

impl Add for Tokens {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            cache_written: self.cache_written.saturating_add(other.cache_written),
            cache_read: self.cache_read.saturating_add(other.cache_read),
            output: self.output.saturating_add(other.output),
        }
    }
}

/// Adds up a request. What is known of a part is never taken for the whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    sum: Tokens,
    counted: bool,
    /// Something of it is not known.
    has_gap: bool,
}

impl Tally {
    /// `None` for a part that is not known.
    pub fn add(&mut self, part: Option<Tokens>) {
        match part {
            Some(part) => {
                self.sum = self.sum + part;
                self.counted = true;
            }
            None => self.has_gap = true,
        }
    }

    pub fn total(&self) -> Option<Tokens> {
        (self.counted && !self.has_gap).then_some(self.sum)
    }
}

/// A count in a few characters, as in "980", "12.4k" or "1.2M".
pub fn short(count: u64) -> String {
    let (unit, name) = match count {
        ..1000 => return count.to_string(),
        // From here on it would be rounded to 1000k.
        1000..999_950 => (1000, "k"),
        _ => (1_000_000, "M"),
    };
    let tenths = (count + unit / 20) / (unit / 10);
    match tenths % 10 {
        0 => format!("{}{name}", tenths / 10),
        rest => format!("{}.{rest}{name}", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: u64, cache_written: u64, cache_read: u64, output: u64) -> Tokens {
        Tokens {
            input,
            cache_written,
            cache_read,
            output,
        }
    }

    #[test]
    fn what_was_read_from_the_cache_is_not_fresh() {
        assert_eq!(tokens(2, 30, 40_000, 500).fresh(), 532);
    }

    #[test]
    fn a_count_that_became_less_tells_nothing() {
        let before = tokens(2, 30, 400, 5);
        assert_eq!(
            tokens(4, 30, 900, 7).since(&before),
            Some(tokens(2, 0, 500, 2))
        );
        assert_eq!(tokens(4, 29, 900, 7).since(&before), None);
        assert_eq!(Tokens::default().since(&before), None);
    }

    #[test]
    fn a_request_with_a_gap_has_no_total() {
        let mut tally = Tally::default();
        assert_eq!(tally.total(), None, "nothing was counted");
        tally.add(Some(tokens(1, 2, 3, 4)));
        tally.add(Some(tokens(10, 20, 30, 40)));
        assert_eq!(tally.total(), Some(tokens(11, 22, 33, 44)));
        tally.add(None);
        tally.add(Some(tokens(1, 1, 1, 1)));
        assert_eq!(tally.total(), None);
    }

    #[test]
    fn counts_are_short() {
        for (count, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1k"),
            (1049, "1k"),
            (1050, "1.1k"),
            (12_449, "12.4k"),
            (999_949, "999.9k"),
            (999_950, "1M"),
            (1_250_000, "1.3M"),
            (32_000_000, "32M"),
        ] {
            assert_eq!(short(count), text, "{count}");
        }
    }
}

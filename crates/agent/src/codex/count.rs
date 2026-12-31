// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a turn took. Codex counts the whole conversation (`total`) and the last answer of the model
//! (`last`), and may tell the same count again.

use redshift_core::spent::{Tally, Tokens};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Count {
    /// The conversation until now. `None` if that is not known, as when an earlier one goes on.
    whole: Option<Tokens>,
    turn: Tally,
}

impl Count {
    pub(super) fn begins_at_nothing(&mut self) {
        self.whole = Some(Tokens::default());
    }

    /// `ThreadTokenUsage`
    pub(super) fn told(&mut self, usage: &Value) {
        let whole = tokens(&usage["total"]);
        let before = self.whole.or_else(|| {
            // After a summary it is told without an answer, and then the summary would be missing.
            let last = tokens(&usage["last"]).filter(|last| *last != Tokens::default())?;
            whole?.since(&last)
        });
        let part = whole.zip(before);
        self.turn
            .add(part.and_then(|(whole, before)| whole.since(&before)));
        self.whole = whole;
    }

    /// Something works for the turn that is not in the count.
    pub(super) fn misses_some(&mut self) {
        self.turn.add(None);
    }

    pub(super) fn turn_ended(&mut self) -> Option<Tokens> {
        std::mem::take(&mut self.turn).total()
    }
}

/// `TokenUsageBreakdown`. Its input has what was read from the cache and written to it in it.
fn tokens(count: &Value) -> Option<Tokens> {
    let input = count["inputTokens"].as_u64()?;
    let cache_read = count["cachedInputTokens"].as_u64()?;
    let cache_written = count["cacheWriteInputTokens"].as_u64().unwrap_or_default();
    Some(Tokens {
        input: input.checked_sub(cache_read)?.checked_sub(cache_written)?,
        cache_written,
        cache_read,
        output: count["outputTokens"].as_u64()?,
    })
}

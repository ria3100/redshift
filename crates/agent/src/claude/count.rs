// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Claude Code says about tokens. Each result has a count of the whole conversation, with
//! subagents and summaries; what is spent is the difference to the count before. A conversation that
//! goes on in another process may begin with the count of the earlier one or without it, so the count
//! is asked for before each request. The one of a turn (`usage`) leaves out the subagents.

use redshift_core::spent::Tokens;
use serde_json::{Value, json};

#[derive(Debug, Default)]
pub(super) struct Count {
    /// The request for the count that has no answer yet.
    asked: Option<String>,
    /// As last told.
    total: Option<Tokens>,
    /// Subagents worked on when that was told.
    is_behind: bool,
}

impl Count {
    /// Not a documented request (seen with 2.1.358). Without `skip_behaviors` the answer takes
    /// seconds.
    pub(super) fn question() -> Value {
        json!({ "subtype": "get_usage", "skip_behaviors": true })
    }

    /// `request` asks for it, and a message follows at once.
    pub(super) fn asked(&mut self, request: String) {
        self.asked = Some(request);
        self.total = None;
        self.is_behind = false;
    }

    /// A count is about to come, so an earlier one says nothing of the message.
    pub(super) fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    pub(super) fn answered(&mut self, response: &Value) {
        if self.asked.is_some() && response["request_id"].as_str() == self.asked.as_deref() {
            self.asked = None;
            self.total = total(&response["response"]["session"]["model_usage"]);
        }
    }

    /// The model answers, so a count that comes now may have a part of that.
    pub(super) fn turn_began(&mut self) {
        self.asked = None;
    }

    /// What was spent since the count before. `None` if that is not known.
    pub(super) fn result(&mut self, result: &Value, subagents: bool) -> Option<Tokens> {
        self.asked = None;
        self.is_behind = subagents;
        let before = std::mem::replace(&mut self.total, total(&result["modelUsage"]));
        self.total?.since(&before?)
    }

    /// No result came since subagents worked on.
    pub(super) fn is_behind(&self) -> bool {
        self.is_behind
    }
}

/// Of all models together.
fn total(models: &Value) -> Option<Tokens> {
    let mut sum = Tokens::default();
    for model in models.as_object()?.values() {
        sum = sum
            + Tokens {
                input: model["inputTokens"].as_u64()?,
                cache_written: model["cacheCreationInputTokens"].as_u64()?,
                cache_read: model["cacheReadInputTokens"].as_u64()?,
                output: model["outputTokens"].as_u64()?,
            };
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(outputs: &[u64]) -> Value {
        let model = |output: &u64| {
            json!({
                "inputTokens": 1,
                "cacheCreationInputTokens": 20,
                "cacheReadInputTokens": 300,
                "outputTokens": output,
            })
        };
        let models = outputs.iter().enumerate();
        models
            .map(|(name, output)| (name.to_string(), model(output)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    fn answer(request: &str, models: &Value) -> Value {
        json!({ "request_id": request, "response": { "session": { "model_usage": models } } })
    }

    fn result(outputs: &[u64]) -> Value {
        json!({ "modelUsage": models(outputs) })
    }

    #[test]
    fn a_turn_took_what_was_added_for_all_models() {
        let mut count = Count::default();
        count.asked("a".into());
        count.answered(&answer("a", &models(&[4])));
        count.turn_began();
        let spent = Tokens {
            input: 1,
            cache_written: 20,
            cache_read: 300,
            output: 11,
        };
        assert_eq!(count.result(&result(&[5, 10]), false), Some(spent));
        let none = Some(Tokens::default());
        assert_eq!(count.result(&result(&[5, 10]), false), none);
    }

    #[test]
    fn without_a_sound_count_before_nothing_is_known() {
        let begin = |request: &str, response: Value| {
            let mut count = Count::default();
            count.asked("a".into());
            count.answered(&answer("0", &models(&[1])));
            count.turn_began();
            assert_eq!(count.result(&result(&[5]), false), None, "{request}");
            count.asked(request.into());
            count.answered(&response);
            count.turn_began();
            count
        };
        let refused = json!({ "request_id": "b", "subtype": "error", "error": "?" });
        let mut part = models(&[1]);
        part["0"]["outputTokens"] = json!("1");
        for (response, why) in [
            (refused, "refused"),
            (answer("b", &part), "another shape"),
            (answer("b", &models(&[9])), "it became less"),
            (answer("c", &models(&[1])), "of another request"),
        ] {
            let mut count = begin("b", response);
            assert_eq!(count.result(&result(&[5]), false), None, "{why}");
        }
        let mut late = Count::default();
        late.asked("a".into());
        late.turn_began();
        late.answered(&answer("a", &models(&[1])));
        assert_eq!(late.result(&result(&[5]), false), None);
        assert_eq!(late.result(&json!({}), false), None);
        assert_eq!(late.result(&result(&[6]), false), None);
    }
}

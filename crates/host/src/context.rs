// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How full the agent's memory of a conversation is, as the user is told.

use redshift_agent::Context;
use redshift_protocol::contract::{ContextItem, StateMeaning};

/// Up to this part there is nothing to do about it, and nothing is said.
const TOLD: f64 = 0.8;
const NEARLY_FULL: f64 = 0.9;

/// `None` if it need not be told.
pub(crate) fn item(context: Context) -> Option<ContextItem> {
    #[expect(clippy::cast_precision_loss, reason = "it is shown as a percentage")]
    let part = context.used as f64 / context.limit as f64;
    (part >= TOLD).then(|| ContextItem {
        // An estimate can be over the limit.
        part: part.min(1.0),
        used: context.used,
        limit: context.limit,
        compacts_at: context.compacts_at,
        meaning: if part >= NEARLY_FULL {
            StateMeaning::Failed
        } else {
            StateMeaning::Other
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_conversation_that_fills_up_is_told() {
        let told = |used| {
            let context = Context {
                used,
                limit: 1000,
                compacts_at: Some(950),
            };
            item(context).map(|item| (item.part, item.meaning))
        };
        assert_eq!(told(799), None);
        assert_eq!(told(800), Some((0.8, StateMeaning::Other)));
        assert_eq!(told(899), Some((0.899, StateMeaning::Other)));
        assert_eq!(told(900), Some((0.9, StateMeaning::Failed)));
        assert_eq!(told(1200), Some((1.0, StateMeaning::Failed)));
    }
}

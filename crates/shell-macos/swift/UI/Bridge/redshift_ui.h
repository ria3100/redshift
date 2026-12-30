// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Functions Rust exports to the Swift UI (src/swift_ui/mod.rs). Values cross as JSON in the
// shapes of crates/host/src/contract.rs (Swift: Generated/Contract.swift).

#include <stddef.h>
#include <stdint.h>

/// Queues an action from a view. It runs on a later turn of the main run loop.
void redshift_ui_action(uint64_t view, const uint8_t *json, size_t len);

/// Tells Rust a view is gone.
void redshift_ui_view_closed(uint64_t view);

/// A UI string in the app's language. `args` is null or a JSON object of Fluent arguments.
/// Free the result with redshift_ui_free_string.
char *redshift_ui_text(const char *key, const char *args);
void redshift_ui_free_string(char *text);

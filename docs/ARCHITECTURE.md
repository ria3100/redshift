# Architecture

Redshift is one Rust executable. Its screens are written in SwiftUI and linked into it as static libraries. The look of the screens is in [DESIGN.md](../crates/shell-macos/swift/DesignSystem/DESIGN.md).

## Who owns what

- `crates/core` keeps the data without any I/O besides saving: `Workspace` (projects, tasks, bots), `Timeline` (what happened in a chat, grouped into rows), `Store` (JSON files written atomically, readable by the user only).
- `crates/agent` speaks the CLI's protocol as lines in and events out. It starts no process, so tests run it on recorded lines.
- `crates/shell-macos`, Rust side: `controller.rs` holds the one state and runs every action; `process.rs` runs `claude`; `snapshot.rs` turns the state into what the screens show; `app.rs` makes the window.
- `crates/shell-macos/swift/UI`: what is drawn and how it is interacted with, and text being edited.

## Agents

- One `claude -p` process per task with stream-json on both sides, in the project's folder, with the user's own settings, `CLAUDE.md`, hooks and MCP servers. It starts at the first message and stays for the next ones. A change of model or bot restarts it at the next message with `--resume`.
- A message sent while it works steers the turn. The window can be closed meanwhile; quitting ends the processes.
- Output is gathered for 50 ms before the screens are updated.
- Permission prompts wait as approvals. An approval shows all of the call, takes no input for 0.6 s, has no key equivalent, and is answered once, by the ID it was drawn with.
- A message written while an approval waits is sent as the user's own message, and then the call is denied. Instructions inside the denial would be a tool's result, which the agent rightly does not obey.

## Bridge rules

1. **Values in, actions out.** Rust sends a snapshot (a plain value) to make or update a screen; the chat sends only the rows after the first `keep` unchanged ones. Swift sends typed actions. Both are JSON in the shapes declared once in `contract.rs`; the same macro emits the serde types and the Swift `Codable` types, so the two sides cannot drift apart.
2. **Actions never run inside Swift's call.** `redshift_ui_action` only queues; the queue is drained on a later turn of the main run loop, one item at a time with no borrow held. Swift may therefore send from anywhere, including from layout, focus changes or while Rust is updating it.
3. **Rust calls Swift only through `defer_to_swift`**, which goes through the same queue, so calls and actions keep their order. The one synchronous call is creating a view, which happens before the view is in any window and touches no Rust state. Code that holds a `RefCell` borrow must not call into Swift in any other way.
4. **The queue keeps going in nested run loops.** It is drained by a block on the main run loop in its common modes (`CFRunLoopPerformBlock`), not on the main operation queue, which does not run while one of its own operations is inside a modal alert, menu tracking or a live resize. If an item opens such a loop, the items after it, and anything queued meanwhile, run inside it, in queue order and once each; an item must not hold a borrow across a call that may run a nested loop, as with AppKit event handlers.
5. **Panics stop at the boundary.** Every `extern "C"` function and every queued action runs inside `catch_unwind`; a panic is logged and the call returns its fallback (no action, an empty string, a null view). An action that cannot be decoded is logged and dropped. Swift-side traps are not recoverable, so Swift code decodes with `try?` and never force-unwraps data from Rust.
6. **Strings come from Fluent.** `build.rs` turns `locales/en/*.ftl` into a Swift `L10n` enum: a property per message, a function with one parameter per Fluent variable. A missing key fails the Swift build. Lookups go through `redshift_ui_text`, so Fluent is the only catalog and every language falls back the same way everywhere. Text that combines several values arrives from Rust already formatted.
7. **Glass and appearance.** Glass inside an `NSHostingView` keeps the look it was first drawn with when the appearance changes. A screen that uses glass sets `rebuildsOnAppearance` on its `SwiftScreenHost`, which makes the hosting view again on an appearance change; state lives in the screen's model, outside the hosting view, so nothing is lost. Screens without glass leave it off.

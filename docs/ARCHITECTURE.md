# Architecture

Redshift is one Rust executable. Its screens are written in SwiftUI and linked into it as static libraries. The look of the screens is in [DESIGN.md](../crates/shell-macos/swift/DesignSystem/DESIGN.md).

## Who owns what

- `crates/core` keeps the data without any I/O besides saving: `Workspace` (projects, sessions, the app's bots), `Timeline` (what happened in a chat, grouped into rows), `Store` (JSON files written atomically, readable by the user only), `Detail` (what came of a tool call, within limits).
- `crates/agent` speaks the CLI's protocol as lines in and events out. It starts no process, so tests run it on recorded lines.
- `crates/git` runs the `git` command: worktrees, differences between two states of a folder, and where a branch began and is pushed to.
- `crates/shell-macos`, Rust side: `controller.rs` holds the one state and runs every action; `process.rs` runs `claude`; `work.rs` gets a session's folder ready and records what a turn changed; `changes.rs` reads what the changes panel shows; `publish.rs` pushes and asks `gh` about the pull request; `snapshot.rs` turns the state into what the screens show; `app.rs` makes the window.
- `crates/shell-macos/swift/UI`: what is drawn and how it is interacted with, and text being edited.

## Agents

- One `claude -p` process per session with stream-json on both sides, in the session's folder, with the user's own settings, `CLAUDE.md`, hooks and MCP servers. It starts at the first message and stays for the next ones. A change of model or bot restarts it at the next message with `--resume`.
- A message sent while it works steers the turn. The window can be closed meanwhile; quitting ends the processes.
- Output is gathered for 50 ms before the screens are updated.
- What came of each tool call is appended to a file of its own beside the conversation, which is written again and again: at most 24 kB of an output (its two ends) and 600 lines of a change. The chat reads and sends it only for the rows the user opened, and first only a few lines of it.
- What agents, tools and files say is shown with control characters and those that change the direction of text written as their codes (`core::text::visible`), approvals above all. Colors and overwritten lines are taken out of outputs before.
- A project's first session starts in the CLI's auto mode, where its reviewer decides which calls need asking; later ones take the mode of the latest session.
- Permission prompts wait as approvals. An approval shows all of the call, takes no input for 0.6 s, has no key equivalent, and is answered once, by the ID it was drawn with.
- A message written while an approval waits is sent as the user's own message, and then the call is denied. Instructions inside the denial would be a tool's result, which the agent rightly does not obey.
- What is typed after `@` or a leading `/` goes to Rust, which ranks the files that Git does not ignore, or the commands the agent announced, and sends back a few. Before a project's first agent runs, a process that only answers `initialize` lists its commands: no model, no hook, no MCP server.
- An attached image is copied to `sessions/<id>.files`, upright, at most 2000 pixels wide or high and 3.6 MB, and goes with the message in Base64, before the text: the CLI looks for commands and mentions in the last block only. Any other file is named as a mention and stays where it is. Copies that no message has are removed when the session is opened.
- A message can wait in the session's queue (`core/queue.rs`), with its comments and attachments as they were when it was queued. Each turn that ends well sends one, after its changes are recorded, so that they do not mix with the next turn's. A turn that was stopped or failed, and a restart, put the queue on hold until the user resumes it. Queuing never answers an approval or a question.
- A bot is the app's, kept in the workspace, or the project's, a file `.agents/bots/<name>.md`. The file says nothing of a particular agent: `name` and `description` in the front matter, and the instructions as its text. Its symbol and color, and what the user agreed to, are kept in the workspace. Both kinds reach the agent as an addition to its system prompt.
- A project's bots come with its repository, so they are not trusted. `core/bot_file.rs` reads the two keys as values of one line and nothing else of YAML; `bots.rs` opens files without following any symbolic link below the project's folder, up to 50 files of 32 KB. What cannot be read is listed with the reason.
- The user sees all instructions of a project's bot and agrees to them before their first use, and again when the file's SHA-256 is another. The session gets a copy of what was shown, not what the file says by then, and keeps it: a file that changes, also by the agent's hand, changes no session. Files are read from the project's folder, never from a worktree.
- Redshift writes a bot's file only if its content is still what the editor was opened with, keeps the other keys of the front matter, never replaces a file with a new bot, and commits nothing.
- The agent's questions (`AskUserQuestion`) come the same way, in every mode, but are no approvals: `Inquiry` has the choices, and the answers go back in the tool's input. The screen names choices by index, so the agent gets its own labels whatever was shown. A message written instead is sent as the user's own, and the questions are closed. What was answered stays in the conversation as the user's words.

## Where sessions work

- A new session gets a worktree with a branch of its own, or works in the project's folder; the choice is open until its first message. Without a repository or a commit it is the project's folder.
- Worktrees are in `~/.redshift/worktrees/<project>/<branch>`, outside the repository and on a path without spaces. With a temporary profile or `REDSHIFT_DATA` they are in that folder.
- The branch is named in English for the work, by one short call of `claude` with a small model and no tools, or else by the words of the message, or else by two words chosen by chance ("quiet-river"). Branches are published, so nothing in the name tells of this app.
- The worktree is made at the first message, on a thread: names, `git worktree add`, then the project's setup command in the login shell with `REDSHIFT_PROJECT` set. Messages wait meanwhile. If it fails or is stopped, they go to the agent with the next message. One call to a small model names the branch and titles the session, in the language of the message; the title replaces only the one taken from that message. A session in the project's folder makes no such call.
- A session that is deleted takes its worktree along. The question says how many files with changes that are not committed would be lost; changes made after it keep the worktree. A branch with commits always stays, and so does one the agent switched to. Commits on no branch are counted in the question.

## Attention

- `core/attention.rs` decides which sessions the user has something to do about, when a snooze ends and what is worth a notification. An approval or a question counts until it is answered; a turn that ended or a snooze that is over, until the user sees the session. The sidebar's list, ⌘J and the notifications all go by it.
- An archived session keeps its conversation and worktree. A message to it, or its agent starting to work, takes it out. A session is not archived while its agent works or waits, or between two turns of its queue; a merged pull request is only a reason to suggest it.
- A snoozed session is quiet: its turns end without a notification. An approval or a question ends the snooze. Times are kept as seconds since 1970; the clock is looked at every minute while a session is snoozed, at launch and when the app comes to the front, so a time that passed meanwhile is noticed.
- A turn that ends is not told if the user stopped it, sees the session (it is selected, the app is in front and its window is open), or if the queue goes on.
- `notify.rs` posts to macOS, one notification per session, and asks for permission at the first. It says the session's title, the project and what kind it is, never a command or the conversation. It is taken back when the session wants no attention any more. A build run by actions writes notifications to standard error instead.

## Changes

- Every state is a Git tree: the files as they are, including new ones, are written to a tree through a temporary index, so the user's own index is not touched. A difference is always one between two trees.
- A tree is recorded before and after each turn, and the end of the turn keeps both.
- In the project's folder, a turn's changes include what others changed there meanwhile.
- Only one reading runs at a time; what changes meanwhile is read once after it. The panel's snapshot is made only when something in it changed.
- Comments are kept with the session until the next message, which carries them with the lines they are about.

## On the way to GitHub

- What needs the conversation or the repository's conventions is asked of the agent in a fixed message: commit, create a pull request, fix failed checks, resolve conflicts. Nothing is asked while it works, and unsent comments stay where they are. The app itself only pushes, never by force, and reads.
- The state is read at the end of a turn, after a push, when the session is selected or the app comes to the front, and every 30 s while the pull request is open and the app is in front. One reading of a session runs at a time.
- `gh pr view` tells of the pull request. When it fails (not installed, offline, not a GitHub remote), what was known of the same branch stays, and creating a pull request is offered only after GitHub has answered. A report on a folder or branch the session has left is dropped.
- The agent may switch branches, as with `gh pr checkout`, so everything is judged by the branch that is checked out. It is compared with the base of its pull request, or else with what the worktree was made from if it is still that branch, or else with the main branch. The app never fetches: while the base here is older than the one on GitHub, changes merged from it can show as the branch's own.
- A push goes to a branch of the same name, or for a pull request of a fork to the address and name that `gh pr checkout` set. If the branch follows one of another name, other than the main one, nothing is pushed and the alert says why.

## Bridge rules

1. **Values in, actions out.** Rust sends a snapshot (a plain value) to make or update a screen; the chat sends only the rows after the first `keep` unchanged ones. Swift sends typed actions. Both are JSON in the shapes declared once in `contract.rs`; the same macro emits the serde types and the Swift `Codable` types, so the two sides cannot drift apart.
2. **Actions never run inside Swift's call.** `redshift_ui_action` only queues; the queue is drained on a later turn of the main run loop, one item at a time with no borrow held. Swift may therefore send from anywhere, including from layout, focus changes or while Rust is updating it.
3. **Rust calls Swift only through `defer_to_swift`**, which goes through the same queue, so calls and actions keep their order. The one synchronous call is creating a view, which happens before the view is in any window and touches no Rust state. Code that holds a `RefCell` borrow must not call into Swift in any other way.
4. **The queue keeps going in nested run loops.** It is drained by a block on the main run loop in its common modes (`CFRunLoopPerformBlock`), not on the main operation queue, which does not run while one of its own operations is inside a modal alert, menu tracking or a live resize. If an item opens such a loop, the items after it, and anything queued meanwhile, run inside it, in queue order and once each; an item must not hold a borrow across a call that may run a nested loop, as with AppKit event handlers.
5. **Panics stop at the boundary.** Every `extern "C"` function and every queued action runs inside `catch_unwind`; a panic is logged and the call returns its fallback (no action, an empty string, a null view). An action that cannot be decoded is logged and dropped. Swift-side traps are not recoverable, so Swift code decodes with `try?` and never force-unwraps data from Rust.
6. **Strings come from Fluent.** `build.rs` turns `locales/en/*.ftl` into a Swift `L10n` enum: a property per message, a function with one parameter per Fluent variable. A missing key fails the Swift build. Lookups go through `redshift_ui_text`, so Fluent is the only catalog and every language falls back the same way everywhere. Text that combines several values arrives from Rust already formatted.
7. **Glass and appearance.** Glass inside an `NSHostingView` keeps the look it was first drawn with when the appearance changes. A screen that uses glass sets `rebuildsOnAppearance` on its `SwiftScreenHost`, which makes the hosting view again on an appearance change; state lives in the screen's model, outside the hosting view, so nothing is lost. Screens without glass leave it off.
